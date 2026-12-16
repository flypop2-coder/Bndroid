import unittest

from art_runtime_evidence import apk_failure, completion_status, signal_failure_status


HELP = "dalvikvm: [options] class [argument ...]\nThe following ART arguments are supported:\n"
MEMORY = "ART_MEMORY_OK low_64m=1 protections=1 holes=1 shared_threads=1 kernel_isolation=1\n"
MEMORY += "ART_PROC_OK stack=1 maps=1 counters=1 snapshots=1 large_read=1 shared_ro=1 mremap=1 log=1\n"
MEMORY += "ART_PAGING_OK discard=1 rss=1 zero_fault=1 usercopy=1 protections=1 atomic_failure=1 cpu_time=1\n"
MEMORY += "ART_REMAP_OK fixed=1 replaced=1 readonly=1 growth_zero=1 source_unmapped=1 atomic_failure=1\n"
PAGING = "LINUX_PAGING_OK discarded=5000 demand_zero=3000\n"
LOG = "ANDROID_LOG pid={} buffer=0 priority=4 tag=bndroid-probe message=PROC_LOG_TRANSPORT_OK\n"
LOGS = LOG.format(4294967298) + LOG.format(8589934594)
JAVA = "ART_JAVA_CORE_OK sum=4950 exceptions=1 collections=1\n"
SIGNALS = "ART_SIGNALS_OK handlers=1 altstack=1 registers=1 masks=1 realtime=1 faults=1 threads=1 restart=1 waits=1\n"
SIGNALS += "ART_SYNC_OK requeue=1 realtime_clock=1 absolute_wait=1\n"
SIGNAL_PROOF = "LINUX_SIGNALS_OK delivered=30 returned=30 interrupted=10 pending=0\n"
PROOF = "BIONIC_DYNAMIC_RUNTIME_OK abi=70 native_processes=2 native_exits=2 native_reaped=2 remaining_processes=1 native_handles=0 live_anonymous_pages=0 live_anonymous_tables=0 live_file_descriptions=0 loader=upstream-android-linker peak_anonymous_pages=17000 reclaimed_anonymous_pages=34000\n"
PROCESS = "LINUX_PROCESS_EXIT pid=4294967298 code=0 native_handles=0\nLINUX_PROCESS_EXIT pid=8589934594 code=0 native_handles=0\nLINUX_THREADS_OK created=2 reaped=2 live=0 waiting=0\n"


class EvidenceTests(unittest.TestCase):
    def test_private_services_require_matching_requests_and_process_generations(self):
        from android_catalog import worker_exits, application_entries
        config = {"workers": 4}

        def entry(pid, cls="android.app.ActivityThread"):
            return f"ANDROID_LOG pid={pid} buffer=0 priority=3 tag=AndroidRuntime message=Calling main entry {cls}\n"
        primary = entry(4294967300, "PackageStage") + entry(8589934596)
        request = "APK_WORKER_REQUEST slot=0 target=7\n"
        join = "APK_WORKER_ATTACHED pid=6 uid=10000 profile=5 seq=3\n"
        stop = "APK_PROCESS_END pid=8589934596 uid=10000 profile=2 reason=3 code=137\n"
        end = "APK_WORKER_END pid=4294967302 uid=10000 profile=5 reason=3 code=137\n"
        pool = "APK_WORKER_POOL started=1 reaped=1\n"
        log = primary + request + entry(4294967302) + join + stop + end + pool
        self.assertEqual(worker_exits(log, config), ({"4294967302"}, set()))
        self.assertEqual(application_entries(log, config), application_entries(primary, {}))
        high = log.replace("slot=0", "slot=6").replace("profile=5", "profile=11").replace("seq=3", "seq=9")
        self.assertIsNone(worker_exits(high, config))
        self.assertEqual(worker_exits(high, {"workers": 7}), ({"4294967302"}, set()))
        high = high.replace("profile=11", "profile=12")
        self.assertIsNone(worker_exits(high, {"workers": 7}))
        self.assertEqual(worker_exits(high, {"workers": 7, "webview": True}), ({"4294967302"}, set()))
        for bad in (log.replace(request, ""), log.replace(join, ""), log.replace(stop, ""),
                    log.replace("reaped=1", "reaped=0"), log.replace("uid=10000", "uid=10001"),
                    log.replace("seq=3", "seq=4"), log.replace("slot=0", "slot=1"),
                    log.replace("pid=6 ", "pid=7 "), log + end, log.replace(end, "")):
            self.assertIsNone(worker_exits(bad, config))
        self.assertIsNone(worker_exits(log, dict(config, webview=True)))
        self.assertEqual(application_entries(log.replace(entry(4294967302), ""), config), [])
        normal = log.replace(end, "LINUX_PROCESS_EXIT pid=4294967302 code=0 native_handles=0\n"
                            + end.replace("reason=3 code=137", "reason=1 code=0"))
        self.assertEqual(worker_exits(normal, config), ({"4294967302"}, {"4294967302"}))

    def test_unused_webview_needs_explicit_empty_pool(self):
        from art_runtime_evidence import renderer_exits
        pool = "APK_RENDERER_POOL started=0 reaped=0\n"
        self.assertEqual(renderer_exits(pool), (0, set()))
        for bad in ("", pool + pool, "APK_RENDERER_CLIENT count=1 flags=1\n" + pool,
                    pool.replace("started=0", "started=1"), pool.replace("reaped=0", "reaped=1")):
            self.assertIsNone(renderer_exits(bad))

    def test_webview_reuses_a_slot_only_after_retiring_its_generation(self):
        from android_catalog import application_entries
        from art_runtime_evidence import renderer_exits

        def entry(pid, cls="android.app.ActivityThread"):
            return f"ANDROID_LOG pid={pid} buffer=0 priority=3 tag=AndroidRuntime message=Calling main entry {cls}\n"
        join = "APK_RENDERER_ATTACHED pid=6 uid=99000 profile=5 seq=2\n"
        first = "4294967302"
        second = "8589934598"
        end = f"APK_RENDERER_END pid={first} uid=99000 reason=1 code=0\n"
        exited = f"LINUX_PROCESS_EXIT pid={first} code=0 native_handles=0\n"
        stop = "APK_PROCESS_END pid=8589934596 uid=10000 profile=2 reason=3 code=137\n"
        log = (entry(4294967300, "PackageStage") + entry(8589934596) + entry(first)
               + join + exited + end + entry(second) + join + stop
               + f"APK_RENDERER_END pid={second} uid=99000 reason=3 code=137\n")
        self.assertEqual(application_entries(log, {"webview": True}),
                         [("4294967300", "PackageStage"), ("8589934596", "android.app.ActivityThread")])
        self.assertEqual(renderer_exits(log), (2, {first}))
        for bad in (log.replace(second, first), log.replace(exited, ""), log.replace(stop, ""),
                    log.replace(end, ""), log.replace("code=0", "code=9"), log.replace("pid=6 ", "pid=7 "),
                    log.replace(join, "", 1), log.replace(entry(second), "", 1)):
            self.assertIsNone(renderer_exits(bad))

    def test_loopback_requires_matching_manager_decision_and_live_app_work(self):
        from android_catalog import loopback_proof
        from art_runtime_evidence import poll_closed
        package = dict(loopback_policy=1, counter_demo=True, version=26, screen="capture")
        stage = dict(loopback="1")
        text = ("ACTIVITY_THREAD_LOOPER_OK pid=7\nLINUX_APK_LOOPBACK pid=7 allowed=1\n"
                "APK_BIND_SENT pid=7\nAPK_ACTIVITY_SENT pid=7\n"
                "ANDROID_LOG pid=4294967303 buffer=0 priority=4 tag=bndroid-counter "
                "message=COUNTER_LOOPBACK_OK ipv4=1 ipv6=1 eof=2 reply=42 external=0\n"
                "APK_SCREEN_CLOSED pid=7\nLINUX_POLL_OK tcp=7 connects=2 accepts=2\n")
        self.assertTrue(loopback_proof(text, stage, "4294967303", package))
        for old, new in (("tcp=7", "tcp=6"), ("connects=2", "connects=1"), ("accepts=2", "accepts=1"),
                         ("allowed=1", "allowed=0"), ("pid=7 allowed", "pid=8 allowed"),
                         ("external=0", "external=1"), ("pid=4294967303", "pid=7")):
            self.assertFalse(loopback_proof(text.replace(old, new), stage, "4294967303", package))
        self.assertFalse(loopback_proof(text, {}, "4294967303", package))
        self.assertFalse(loopback_proof(text, stage, "4294967303", dict(package, loopback_policy=0)))
        poll = dict(live="0", watches="0", eventfds="1", epolls="2", tcp="7",
                    connects="2", accepts="2", closed="10")
        self.assertTrue(poll_closed(poll))
        self.assertFalse(poll_closed(dict(poll, accepts="3")))
        self.assertFalse(poll_closed(dict(poll, closed="9")))

    def test_no_stream_permission_means_no_endpoints(self):
        from android_catalog import loopback_proof
        notes = dict(loopback_policy=1, notes_demo=True, version=7, screen="capture")
        text = ("ACTIVITY_THREAD_LOOPER_OK pid=7\nLINUX_APK_LOOPBACK pid=7 allowed=0\n"
                "APK_BIND_SENT pid=7\nANDROID_LOG pid=7 buffer=0 priority=4 "
                "tag=bndroid-notes message=NOTE_LOOPBACK_DENIED\nLINUX_POLL_OK tcp=0 connects=0 accepts=0\n")
        self.assertTrue(loopback_proof(text, dict(loopback="0"), "7", notes))
        self.assertFalse(loopback_proof(text.replace("tcp=0", "tcp=1"), dict(loopback="0"), "7", notes))
        self.assertFalse(loopback_proof(text.replace("DENIED", "PASSED"), dict(loopback="0"), "7", notes))

    def test_local_broadcast_requires_exact_matching_callbacks(self):
        from android_catalog import broadcast_proof
        log = ("APK_ACTIVITY_SENT pid=4\n"
               "APK_BROADCAST_REGISTER actions=1\nAPK_BROADCAST_REGISTER actions=2\n"
               "APK_BROADCAST_REGISTER actions=2\nAPK_BROADCAST_REGISTER actions=1\n"
               "APK_BROADCAST_SEND scoped=0 delivered=0\nAPK_BROADCAST_SEND scoped=1 delivered=2\n"
               "APK_BROADCAST_UNREGISTER removed=1\nAPK_BROADCAST_SEND scoped=0 delivered=1\n"
               "APK_BROADCAST_UNREGISTER removed=1\nAPK_BROADCAST_SEND scoped=1 delivered=0\n"
               "ANDROID_LOG pid=42 buffer=0 priority=4 tag=bndroid-counter "
               "message=COUNTER_BROADCAST_OK receivers=2 callbacks=3 rejected=3 removed=2\n"
               "APK_SCREEN_CLOSED pid=5\n")
        self.assertTrue(broadcast_proof(log, "42"))
        miss = "APK_BROADCAST_ABSENT delivered=0\n"
        peers = log.replace("APK_BROADCAST_SEND", miss * 2 + "APK_BROADCAST_SEND", 1)
        self.assertTrue(broadcast_proof(peers, "42", peers=True))
        self.assertFalse(broadcast_proof(log, "42", peers=True))
        self.assertFalse(broadcast_proof(peers.replace(miss, "", 1), "42", peers=True))
        self.assertFalse(broadcast_proof(peers.replace("ABSENT delivered=0", "ABSENT delivered=1"),
                                         "42", peers=True))
        for line in log.splitlines(keepends=True):
            self.assertFalse(broadcast_proof(log.replace(line, "", 1), "42"))
        for old, new in (("pid=42", "pid=14"), ("delivered=0", "delivered=1"), ("rejected=3", "rejected=0"),
                         ("scoped=0", "scoped=1"), ("actions=2", "actions=3"), ("callbacks=3", "callbacks=4")):
            self.assertFalse(broadcast_proof(log.replace(old, new), "42"))

    def test_shared_counter_requires_matching_native_aliases_and_guest_file_activity(self):
        from android_catalog import shared_counter_proof
        prefix = "ANDROID_LOG pid=8 buffer=0 priority=4 tag=bndroid-counter message="
        proof = (prefix + "COUNTER_NDK_OK library=libandroid.so\n" + prefix +
                 "COUNTER_MMAP_OK bytes=4 aliases=2 closed=1 value=42\n" + prefix +
                 "COUNTER_JNI_OK uid=10000\nAPK_PRIVATE_IO pid=8 locks=0 shared_maps=2\n")
        self.assertTrue(shared_counter_proof(proof, "8"))
        for before, after in [("IO pid=8", "IO pid=18"), ("shared_maps=2", "shared_maps=1"),
                              ("closed=1", "closed=0"), ("value=42", "value=41")]:
            self.assertFalse(shared_counter_proof(proof.replace(before, after), "8"))

    def test_filechannel_needs_real_detach_counts_for_the_bound_application(self):
        from android_catalog import private_mapping_proof
        app = "ANDROID_LOG pid=8 buffer=0 priority=4 tag=bndroid-counter message="
        jni = app + "COUNTER_PRIVATE_FD_OK readonly=1 detached=1 discard=1 noexec=1\n"
        log = ("APK_BIND_SENT pid=4\n" + app +
               "COUNTER_PRIVATE_MAP_OK views=2 unaligned=1 isolated=1 force=1 unlinked=1\n" + jni +
               app + "COUNTER_APPLICATION_OK pid=4\nAPK_PRIVATE_IO pid=8 locks=0 shared_maps=2 private_maps=3\n"
               "LINUX_PAGING_OK discarded=19 cow=4 cow_usercopy=1\n")
        self.assertTrue(private_mapping_proof(log, "8", True))
        self.assertTrue(private_mapping_proof(log.replace(jni, ""), "8", False))
        for before, after in [(jni, ""), ("private_maps=3", "private_maps=2"), ("cow=4", "cow=3"),
                              ("cow_usercopy=1", "cow_usercopy=-1"), ("IO pid=8", "IO pid=7"),
                              ("force=1", "force=0"), ("noexec=1", "noexec=0"), ("cow=4", "cow=none")]:
            self.assertFalse(private_mapping_proof(log.replace(before, after), "8", True), before)

    def test_asset_and_watch_proofs_require_guest_apis_and_kernel_release(self):
        from android_catalog import ndk_proof, watch_proof
        prefix = "ANDROID_LOG pid=8 buffer=0 priority=4 tag=bndroid-counter message="
        asset = ("APK_BIND_SENT pid=4\n" + prefix +
                 "COUNTER_NDK_OK library=libandroid.so asset=1 eof=1 missing=1\n" + prefix + "COUNTER_JNI_OK uid=10000\n")
        self.assertTrue(ndk_proof(asset, "8"))
        self.assertFalse(ndk_proof(asset, "18"))
        self.assertFalse(ndk_proof(asset.replace("eof=1", "eof=0"), "8"))
        record = ("APK_ACTIVITY_SENT pid=4\n" + prefix +
                  "COUNTER_WATCH_OK create=1 modify=1 close=1 move=2 delete=1\nAPK_SCREEN_CLOSED pid=5\n"
                  "LINUX_POLL_OK inotify=1 watch_adds=1 watch_reads=7 live=0 watches=0\n")
        self.assertTrue(watch_proof(record, "8"))
        for before, after in [("pid=8", "pid=18"), ("inotify=1", "inotify=0"), ("watch_adds=1", "watch_adds=0"),
                              ("watch_reads=7", "watch_reads=6"), ("live=0", "live=1"), ("move=2", "move=1")]:
            self.assertFalse(watch_proof(record.replace(before, after), "8"))

    def test_no_frame_requires_an_actually_finished_owner_and_never_passes(self):
        from art_runtime_evidence import before_frame_status
        log = ("APK_ACTIVITY_FINISH uid=10000 seq=1 caller_pid=4\n"
               "APK_ACTIVITY_PAUSED uid=10000 seq=1 caller_pid=4\n"
               "APK_ACTIVITY_STOPPED uid=10000 seq=1 caller_pid=0\n"
               "APK_ACTIVITY_DESTROYED uid=10000 seq=1 caller_pid=0\n"
               "LINUX_PROPERTY_SET name=bndroid.application.ready bytes=8 profile=1\n"
               "APK_BEFORE_FRAME pid=5 app_pid=4 attached=0\n"
               "APK_LIFECYCLE_COMPLETE pid=5 app_pid=4 seq=1\n")
        def status(text, phase="9"):
            return before_frame_status(text, dict(pid="4", uid="10000", seq="1"), dict(pid="5"), dict(phase=phase))
        for phase in ("8", "9", "10", "11", "12"):
            self.assertEqual(status(log, phase), "apk-closed-before-frame")
        self.assertEqual(status(log, "7"), "invalid-before-frame")
        for line in log.splitlines():
            self.assertNotEqual(status(log.replace(line, "")), "apk-closed-before-frame")
        self.assertEqual(status(log + "APK_FRAME seq=1 touches=0\n"), "invalid-before-frame")
        self.assertEqual(status(log.replace("app_pid=4", "app_pid=3")), "invalid-before-frame")

    def test_single_top_intents_require_one_task_and_two_distinct_frames(self):
        from android_task import counter_taps, new_intent_proof
        self.assertEqual((counter_taps(28), counter_taps(29)), (10, 12))
        prefix = "ANDROID_LOG pid=88 buffer=0 priority=4 tag=bndroid-"
        app = prefix + "counter message=COUNTER_RANGE_"
        window = prefix + "preview message=PREVIEW_"
        change = "APK_NEW_INTENT seq=4 depth=2 step="
        visit = "APK_TASK_STEP seq=4 visit=3 step="
        rows = [visit + "4"]
        for index in (1, 2):
            rows.extend([change + "10", window + "PARENT_PAUSED", change + "11",
                         app + f"CHANGED revision={index} large={index % 2}", app + f"RESUMED revision={index}",
                         change + "12", window + "TOP_RESTORED", f"APK_FRAME seq={10+index} touches={4+index}",
                         window + f"TOP_FRAME seq={10+index}"])
        rows.append(visit + "5")
        def valid(records):
            return new_intent_proof("\n".join(records), "88", "4", 12)
        self.assertTrue(valid(rows))
        for i in range(len(rows)):
            self.assertFalse(valid(rows[:i] + rows[i+1:]))
        self.assertFalse(valid(rows + [change + "12"]))
        for old, new in (("depth=2", "depth=1"), ("pid=88", "pid=87"), ("touches=6", "touches=5"),
                         ("seq=12", "seq=11"), ("seq=11", "seq=15"), ("large=1", "large=0")):
            self.assertFalse(valid([row.replace(old, new) for row in rows]))

    def test_package_actions_require_a_live_match_and_both_child_visits(self):
        from android_task import action_queries, action_visits
        app = "ANDROID_LOG pid=88 buffer=0 priority=4 tag=bndroid-counter message=COUNTER_"
        query = "APK_ACTION_QUERY single=1 disabled=0"
        lookup = ["APK_BIND_SENT pid=4", query, "APK_ACTION_QUERY single=0 disabled=0",
                  app + "ROUTE_QUERY matched=1 rejected=8", app + "APPLICATION_OK components=1",
                  "APK_COMPONENT_SET state=2", "APK_ACTION_QUERY single=1 disabled=1",
                  "APK_COMPONENT_SET state=0", query, app + "PROFILE_OK components=1"]
        task = "APK_TASK_OPEN seq=4 visit="
        step = app + "STEP_OPEN count=1 caller=details"
        visits = [task + "1", task + "2", "APK_ACTION_START result=1", task + "3",
                  app + "ROUTE_DELIVERED action=1", step, task + "4", app + "ROUTE_DELIVERED action=0", step]
        self.assertTrue(action_queries("\n".join(lookup[:5]), "88", False))
        self.assertFalse(action_queries("\n".join(lookup[:5]), "88", True))
        for rows, proof, flag in ((lookup, action_queries, True), (visits, action_visits, "4")):
            trace = "\n".join(rows)
            self.assertTrue(proof(trace, "88", flag))
            self.assertFalse(proof(trace, "89", flag))
            for i, line in enumerate(rows):
                self.assertFalse(proof("\n".join(rows[:i] + rows[i+1:]), "88", flag), line)
        self.assertFalse(action_visits("\n".join(visits).replace("result=1", "result=0"), "88", "4"))
        self.assertFalse(action_visits("\n".join(visits), "88", "1"))
        self.assertFalse(action_queries("\n".join(lookup).replace("disabled=1", "disabled=0"), "88", True))

    def test_entry_handoff_requires_original_destruction_before_replacement(self):
        from android_task import entry_proof
        app = "ANDROID_LOG pid=8 buffer=0 priority=4 tag=bndroid-counter message=COUNTER_ENTRY_"
        log = "\n".join(["APK_ACTIVITY_SENT seq=1", "APK_ENTRY_QUEUED seq=1 nested=1 result=0",
                         "APK_ENTRY_FINISH seq=1", "APK_ENTRY_SKIPPED_RESUME seq=1",
                         "APK_ENTRY_DESTROY_REQUEST seq=1", app + "DESTROYED",
                         "APK_ENTRY_DESTROYED seq=1", "APK_ENTRY_REPLACED seq=1 component=org.bndroid.counter.CounterActivity",
                         app + "READY original=1 root=1", "message=COUNTER_ACTIVITY_OK pid=4",
                         "APK_ACTIVITY_RESUMED seq=1", "APK_ACTIVITY_STARTED seq=1"])
        self.assertTrue(entry_proof(log, "8", "1"))
        for line in log.splitlines():
            self.assertFalse(entry_proof(log.replace(line, ""), "8", "1"))
        self.assertFalse(entry_proof(log.replace("result=0", "result=1"), "8", "1"))
        self.assertFalse(entry_proof(log, "4", "1"))

    def test_metadata_changes_are_bounded_and_reset_to_default(self):
        from android_catalog import metadata_proof
        log = ("APK_APPLICATION_NIGHT requested=1 night=0\nAPK_PROVIDER_METADATA default=0 hosts=0\n"
               "APK_PROVIDER_METADATA default=1 hosts=0\nANDROID_LOG message=COUNTER_WIDGETS_OK ids=0\n")
        self.assertTrue(metadata_proof(log))
        self.assertFalse(metadata_proof(log.replace("default=1", "default=0")))
        self.assertFalse(metadata_proof(log + "APK_WIDGET_UNSUPPORTED code=16\n"))

    def test_configuration_evidence_requires_user_queries_and_display_agreement(self):
        from android_catalog import configuration_proof
        log = ("APK_SYNC_MASTER enabled=0\nAPK_USER_PROFILES count=1\nAPK_RESTRICTIONS_APP managed=0\n"
               "APK_UI_MODE normal=1 night=0\nANDROID_LOG pid=4 buffer=0 priority=4 tag=bndroid-counter "
               "message=COUNTER_CONFIG_OK users=1 managed=0 night=0 contrast=0\nAPK_COMPONENT_SET state=2")
        self.assertTrue(configuration_proof(log, "4"))
        for line in log.splitlines():
            self.assertFalse(configuration_proof(log.replace(line, ""), "4"))
        self.assertFalse(configuration_proof(log.replace("night=0", "night=1"), "4"))
        self.assertFalse(configuration_proof(log, "14"))

    def test_reminder_proof_checks_payload_identity_order_and_real_app_callback(self):
        from android_catalog import reminder_proof
        prefix = "ANDROID_LOG pid=42 buffer=0 priority=4 tag=bndroid-counter message="
        rows = ["APK_WIDGET_IDS count=0", prefix + "COUNTER_WIDGETS_OK ids=0 providers=0 pin=0",
                "APK_MANIFEST_RECEIVER scheduled=1", "APK_BROADCAST_SEND scoped=0 delivered=1",
                "APK_PENDING_CREATE once=1 replaced=0 live=1", "APK_PENDING_CREATE once=1 replaced=0 live=2",
                "APK_PENDING_SCHEDULE elapsed=0 scheduled=1", "APK_PENDING_CANCEL live=1 scheduled=0",
                "APK_PENDING_MISS", "APK_PENDING_REUSE updated=1", "APK_PENDING_SCHEDULE elapsed=1 scheduled=1",
                "APK_MANIFEST_RECEIVER scheduled=1", "APK_PENDING_SEND alarm=1 delivered=1 live=0",
                "APK_PENDING_MISS", prefix + "COUNTER_REMINDER_OK direct=1 alarm=1 identifiers=2 canceled=1",
                "APK_SCREEN_CLOSED pid=5"]
        log = "\n".join(rows)
        self.assertTrue(reminder_proof(log, "42"))
        self.assertFalse(reminder_proof(log, "4"))
        for row in rows:
            self.assertFalse(reminder_proof(log.replace(row, "", 1), "42"))
        self.assertFalse(reminder_proof(log.replace("identifiers=2", "identifiers=1"), "42"))

    def test_apk_thread_high_water_and_limit_failures(self):
        from art_runtime_evidence import apk_thread_pool
        log = "LINUX_THREAD_POOL capacity=96 peak=65 exhausted=0\n"
        self.assertTrue(apk_thread_pool(log, "98", True))
        extended = log.replace("96", "224").replace("65", "126")
        self.assertTrue(apk_thread_pool(extended, "127", True))
        large = log.replace("96", "480").replace("65", "352")
        self.assertTrue(apk_thread_pool(large, "477", True))
        self.assertFalse(apk_thread_pool(large.replace("352", "481"), "600", True))
        self.assertFalse(apk_thread_pool(extended.replace("126", "225"), "250", True))
        self.assertTrue(apk_thread_pool("", "24"))
        self.assertFalse(apk_thread_pool("", "24", True))
        self.assertFalse(apk_thread_pool(log, "64"))
        self.assertFalse(apk_thread_pool(log * 2, "98"))
        for bad in ["0", "-1", "97", "x"]:
            self.assertFalse(apk_thread_pool(log.replace("65", bad), "98"))
        self.assertFalse(apk_thread_pool(log.replace("exhausted=0", "exhausted=1"), "98"))

    def test_profile_evidence_covers_accounts_sync_and_component_overrides(self):
        from android_catalog import profile_proof
        rows = ["APK_ACTIVITY_SENT pid=4", "APK_ACCOUNT_LIST authenticators=0 count=0",
                "APK_ACCOUNT_LIST authenticators=0 count=0", "APK_ACCOUNT_LIST authenticators=1 count=0",
                "APK_PROFILES_TARGETS count=0", "APK_SYNC_MASTER enabled=0", "APK_COMPONENT_SET state=2",
                "APK_COMPONENT_SET state=0", "APK_ACCOUNT_FEATURES accounts=0",
                "ANDROID_LOG pid=42 buffer=0 priority=4 tag=bndroid-counter "
                "message=COUNTER_PROFILE_OK accounts=0 targets=0 sync=0 components=1", "APK_SCREEN_CLOSED pid=5"]
        log = "\n".join(rows)
        self.assertTrue(profile_proof(log, "42"))
        self.assertFalse(profile_proof(log, "4"))
        for row in rows:
            self.assertFalse(profile_proof(log.replace(row, "", 1), "42"))
        for old, new in (("state=2", "state=1"), ("enabled=0", "enabled=1"), ("targets=0", "targets=1")):
            self.assertFalse(profile_proof(log.replace(old, new), "42"))

    def test_pending_sender_tracks_identity_alarm_and_cancel(self):
        from android_catalog import pending_proof
        prefix = "ANDROID_LOG pid=42 buffer=0 priority=4 tag=bndroid-counter message=COUNTER_"
        rows = ["MISS", "CREATE once=0 replaced=0 live=1", "REUSE updated=0",
                "SCHEDULE elapsed=0 scheduled=1", "UNSCHEDULE scheduled=0", "CREATE once=0 replaced=1 live=1",
                "CANCELED", "SEND alarm=0 delivered=1 live=1", "SCHEDULE elapsed=1 scheduled=1",
                "CANCEL live=0 scheduled=0", "CANCELED", "MISS", "CREATE once=1 replaced=0 live=1",
                "SCHEDULE elapsed=1 scheduled=1", "SCHEDULE elapsed=1 scheduled=1", "REUSE updated=1",
                "SEND alarm=1 delivered=1 live=0", "CANCELED", "MISS"]
        log = (prefix + "BROADCAST_OK receivers=2\n" + "".join("APK_PENDING_" + s + "\n" for s in rows)
               + "APK_BROADCAST_UNREGISTER removed=1\n" + prefix + "PENDING_OK direct=1 delayed=1 updated=1 stale=3\n"
               + "APK_SCREEN_CLOSED pid=5\n")
        self.assertTrue(pending_proof(log, "42"))
        self.assertFalse(pending_proof(log, "4"))
        for line in log.splitlines(keepends=True):
            self.assertFalse(pending_proof(log.replace(line, "", 1), "42"))
        for old, new in (("alarm=1", "alarm=0"), ("updated=1", "updated=0"),
                         ("replaced=1", "replaced=0"), ("scheduled=0", "scheduled=1"), ("live=0", "live=1")):
            self.assertFalse(pending_proof(log.replace(old, new), "42"))

    def test_local_pairs_have_balanced_endpoints_and_real_transfers(self):
        from android_catalog import pipe_proof
        from art_runtime_evidence import poll_closed
        log = ("APK_ACTIVITY_SENT pid=4\nANDROID_LOG pid=42 buffer=0 priority=4 tag=bndroid-counter "
               "message=COUNTER_PIPE_OK bytes=6 eof=1 poll=1 error=1 duplex=1\nAPK_SCREEN_CLOSED pid=5\n"
               "LINUX_POLL_OK local=8 local_reads=4 local_writes=4 live=0 watches=0\n")
        self.assertTrue(pipe_proof(log, "42"))
        for old, new in (("pid=42", "pid=43"), ("local=8", "local=9"), ("local_reads=4", "local_reads=3"),
                         ("error=1", "error=0"), ("live=0", "live=1")):
            self.assertFalse(pipe_proof(log.replace(old, new), "42"))
        counts = dict(live="0", watches="0", epolls="1", eventfds="2", closed="11", local="8")
        self.assertTrue(poll_closed(counts))
        self.assertTrue(poll_closed(dict(counts, unix="3", closed="14")))
        self.assertFalse(poll_closed(dict(counts, unix="1")))
        self.assertFalse(poll_closed(dict(counts, unix="-1", closed="10")))
        self.assertFalse(poll_closed(dict(counts, closed="10")))
        self.assertFalse(poll_closed(dict(counts, local="9", closed="12")))
        self.assertFalse(poll_closed(dict(counts, local="-2", closed="1")))

    def test_supervised_failure_requires_cleanup_and_expected_peer(self):
        cleanup = ("LINUX_RUNTIME_FAILURE_CLEANUP live_processes=1 faulted=0 reaped=5 "
                   "live_pages=0 live_tables=0 live_files=0\n")
        stage = cleanup.replace("reaped=5", "reaped=3") + "APK_SESSION_FAILED reason=package-stage uid=1003\n"
        flag = ("ANDROID_LOG pid=4 buffer=0 priority=6 tag=bndroid-package message=Package preparation failed "
                "java.lang.IllegalStateException: Inconsistent feature flag test.key\n")
        setup = "APK_SERVICE_SETUP_FAILED stage=package uid=1001\n"
        self.assertEqual(apk_failure(setup + stage), "apk-service-setup")
        self.assertEqual(apk_failure("APK_SERVICE_SETUP_FAILED status=-1 uid=1001\n" + stage),
                         "apk-service-setup")
        self.assertEqual(apk_failure(setup.replace("1001", "10000") + stage), "apk-package-rejected")
        self.assertEqual(apk_failure(flag + stage), "apk-flag-storage")
        self.assertEqual(apk_failure(flag.replace("bndroid-package", "other") + stage), "apk-package-rejected")
        self.assertEqual(apk_failure(flag + stage.replace("live_pages=0", "live_pages=1")), "invalid-apk-failure")
        failure = cleanup + "APK_SESSION_FAILED reason=manager-exit uid=1001\n"
        self.assertEqual(apk_failure(failure), "apk-manager-exit")
        self.assertIsNone(apk_failure(cleanup))
        self.assertEqual(apk_failure(failure.replace("live_files=0", "live_files=1")), "invalid-apk-failure")
        self.assertEqual(apk_failure(failure.replace("uid=1001", "uid=1002")), "invalid-apk-failure")
        self.assertEqual(apk_failure(failure + "kernel panic: broken\n"), "guest-failure")
        self.assertEqual(apk_failure(cleanup.replace("reaped=5", "reaped=3") +
                                     "APK_SESSION_FAILED reason=package-stage uid=1003\n"), "apk-package-rejected")
        crash = "ANDROID_LOG pid=8589934596 buffer=4 priority=6 tag=AndroidRuntime message=FATAL EXCEPTION: main\n"
        self.assertEqual(apk_failure(crash + failure), "apk-runtime-crash")


    def test_activity_thread_requires_real_handler_callback_and_forced_app_teardown(self):
        records = "APPLICATION_MANAGER_READY pid=3 uid=1001 target_uid=10000 profile=2 seq=1\n"
        records += "ACTIVITY_THREAD_ATTACHED pid=4 uid=10000 profile=2 seq=1\n"
        records += "ACTIVITY_THREAD_LOOPER_OK pid=4 uid=10000 profile=2 seq=1 callback_pid=0 original_handler=1\n"
        records += "ACTIVITY_THREAD_CLIENT_OK pid=5 uid=1002 app_pid=4 seq=1 unauthorized_attach=1 original_looper=1\n"
        records += "LINUX_PROPERTY_SET name=bndroid.application.ready bytes=0 profile=1\n"
        records += "ACTIVITY_THREAD_DEAD pid=4 uid=10000 profile=2 seq=1\n"
        records += "LINUX_BINDER_OK opened=4 closed=4 submitted=12 replied=10 oneway=2 deaths=1 security_contexts=8 connections=0 transactions=0 buffers=0 nodes=0 references=0 call_frames=0 pending_fds=0\n"
        records += "LINUX_POLL_OK timers=1 epolls=1 eventfds=1 external=4 closed=7 external_delivered=3 live=0 watches=0\n"
        records += "LINUX_PROCESS_EXIT pid=4294967299 code=0 native_handles=0\nLINUX_PROCESS_EXIT pid=4294967301 code=0 native_handles=0\nLINUX_THREADS_OK created=9 reaped=9 live=0 waiting=0\n"
        records += PROOF.replace("native_processes=2 native_exits=2 native_reaped=2", "native_processes=4 native_exits=2 native_killed=2 native_reaped=4")
        self.assertEqual(completion_status(records, "framework-activitythread"), "framework-activitythread-passed")
        for old, new, error in (("callback_pid=0", "callback_pid=4", "invalid-activity-thread-callback"),
                                ("ACTIVITY_THREAD_DEAD", "MISSING_DEATH", "missing-activity-thread-proof"),
                                ("pid=4294967299", "pid=4294967300", "invalid-activity-thread-exits"),
                                ("native_killed=2", "native_killed=0", "invalid-cleanup-proof"),
                                ("opened=4", "opened=3", "missing-activity-thread-transport-proof"),
                                ("bytes=0 profile=1", "bytes=0 profile=2", "missing-activity-thread-readiness-revocation"),
                                ("oneway=2", "oneway=0", "missing-activity-thread-transport-proof"),
                                ("seq=1", "seq=2", "invalid-native-launch-permit-proof")):
            self.assertEqual(completion_status(records.replace(old, new), "framework-activitythread"), error)

    def test_apk_requires_generation_bound_parser_application_and_controller(self):
        package = dict(package="org.example", launcher="org.example.Main", uid=10000,
                       sha256="a" * 64, target=36, version=2, counter_demo=True)
        records = """APPLICATION_MANAGER_READY pid=3 uid=1001 target_uid=10000 profile=2 seq=1
ANDROID_LOG pid=4294967300 buffer=0 priority=3 tag=AndroidRuntime message=Calling main entry PackageStage
APK_REGISTERED pid=4 package=org.example launcher=org.example.Main target=36 version=2 uid=10000 sha256=DIGEST providers=1
ANDROID_LOG pid=4294967300 buffer=0 priority=4 tag=bndroid-package message=PACKAGE_STAGE_OK pid=4 uid=1003 package=org.example sha256=DIGEST
ANDROID_LOG pid=4294967300 buffer=0 priority=3 tag=AndroidRuntime message=Shutting down VM
LINUX_PROCESS_EXIT pid=4294967300 code=0 native_handles=0
ANDROID_LOG pid=8589934596 buffer=0 priority=3 tag=AndroidRuntime message=Calling main entry android.app.ActivityThread
ACTIVITY_THREAD_ATTACHED pid=4 uid=10000 profile=2 seq=1
ACTIVITY_THREAD_LOOPER_OK pid=4 uid=10000 profile=2 seq=1 callback_pid=0 original_handler=1
APK_BIND_SENT pid=4 uid=10000 seq=1 package=org.example
APK_PROVIDERS_READY pid=4 uid=10000 seq=1 count=1
ANDROID_LOG pid=8589934596 buffer=0 priority=4 tag=bndroid-counter message=COUNTER_APPLICATION_OK package=org.example pid=4 uid=10000 resources=1 package_info=1 class_loader=1 main_looper=1 private_files=1 preferences=1 provider_query=1
APK_BOUND pid=4 uid=10000 seq=1 package=org.example on_create_ns=123
LINUX_PROPERTY_SET name=bndroid.application.ready bytes=4 profile=1
APK_CONTROL_OK pid=5 app_pid=4 unauthorized_finish=1 phase=6
ACTIVITY_THREAD_CLIENT_OK pid=5 uid=1002 app_pid=4 seq=1 unauthorized_attach=1 original_looper=1
LINUX_PROCESS_EXIT pid=4294967301 code=0 native_handles=0
LINUX_PROPERTY_SET name=bndroid.application.ready bytes=0 profile=1
ACTIVITY_THREAD_DEAD pid=4 uid=10000 profile=2 seq=1
LINUX_PROCESS_EXIT pid=4294967299 code=0 native_handles=0
LINUX_THREADS_OK created=17 reaped=17 live=0 waiting=0
LINUX_BINDER_OK opened=5 closed=5 submitted=33 replied=30 oneway=3 deaths=1 security_contexts=22 connections=0 transactions=0 buffers=0 nodes=0 references=0 call_frames=0 pending_fds=0 fds_submitted=2 fds_delivered=2 fd_install_failures=0
LINUX_POLL_OK timers=1 epolls=1 eventfds=1 external=4 closed=7 external_delivered=3 live=0 watches=0
""".replace("DIGEST", package["sha256"])
        records += PROOF.replace("native_processes=2 native_exits=2 native_reaped=2",
                                 "native_processes=5 native_exits=3 native_killed=2 native_reaped=5")
        success = "framework-apk-passed"
        self.assertEqual(completion_status(records, "framework-apk", package), success)
        self.assertNotEqual(completion_status(records, "framework-apk"), success)
        signer = "d" * 64
        catalog = dict(package, version=4, certificates=[signer], signer_sha256=signer)
        signed = records.replace("version=2", "version=4").replace(
            f"sha256={package['sha256']}\n", f"sha256={package['sha256']} signers={signer} features=0\n"
        ).replace("provider_query=1", "provider_query=1 identity=1 signatures=1 resolver=1 camera_denied=1 features=0")
        self.assertEqual(completion_status(signed, "framework-apk", catalog), success)
        for old, new in (("signers=d", "signers=b"), ("features=0", "features=3"),
                         ("identity=1", "identity=0"), ("camera_denied=1", "camera_denied=0"),
                         ("resolver=1", "resolver=0"),
                         ("signatures=1", "signatures=0"), ("8589934596 buffer=0 priority=4",
                                                           "4294967300 buffer=0 priority=4")):
            with self.subTest(field=old):
                self.assertNotEqual(completion_status(signed.replace(old, new), "framework-apk", catalog), success)
        network_app = dict(catalog, version=5, offline_services=True)
        network_events = "".join(f"APK_NETWORK_{event} id={i} uid=10000\n"
                                 for i in (1, 2) for event in ("TRACK", "RELEASE"))
        connected = signed.replace("version=4", "version=5").replace(
            "features=0", "features=0 network_state=1"
        ).replace("identity=1", "identity=1 ops=1 traffic=1 offline=1 callbacks=2").replace(
            "APK_PROVIDERS_READY ", network_events + "APK_PROVIDERS_READY ")
        self.assertEqual(completion_status(connected, "framework-apk", network_app), success)
        for old, new in (("ops=1", "ops=0"), ("callbacks=2", "callbacks=1"),
                         ("network_state=1", "network_state=0"), ("traffic=1", "traffic=0"),
                         ("TRACK id=2", "TRACK id=1"), ("RELEASE id=2", "RELEASE id=1"),
                         ("RELEASE id=1 uid=10000", "RELEASE id=1 uid=10003"),
                         (network_events, "APK_CONNECTIVITY_UNSUPPORTED code=92\n" + network_events),
                         (network_events, network_events * 2)):
            with self.subTest(field=old):
                self.assertNotEqual(completion_status(connected.replace(old, new), "framework-apk", network_app), success)
        for invalid in ([], [signer, signer], ["0" * 64]):
            self.assertNotEqual(completion_status(signed, "framework-apk", dict(catalog, certificates=invalid)), success)
        for old, new in (("on_create_ns=123", "on_create_ns=0"), ("phase=6", "phase=3"),
                         ("resources=1", "resources=0"), ("private_files=1", "private_files=0"),
                         ("preferences=1", "preferences=0"), ("fds_delivered=2", "fds_delivered=1"),
                         ("provider_query=1", "provider_query=0"), ("providers=1", "providers=0"),
                         ("count=1", "count=2"), ("APK_PROVIDERS_READY", "MISSING"),
                         ("APK_PROVIDERS_READY pid=4", "APK_PROVIDERS_READY pid=5"),
                         ("uid=1003", "uid=10000"), ("8589934596", "4294967300"),
                         ("APK_REGISTERED", "MISSING"), ("APK_BOUND", "MISSING"),
                         ("PACKAGE_STAGE_OK", "MISSING"), ("Shutting down VM", "shutting down"),
                         ("bytes=4", "bytes=0"), ("unauthorized_finish=1", "unauthorized_finish=0"),
                         ("sha256=a", "sha256=b"), ("version=2", "version=3")):
            with self.subTest(field=old):
                self.assertNotEqual(completion_status(records.replace(old, new), "framework-apk", package), success)

        external = dict(package, counter_demo=False)
        no_providers = records.replace("providers=1", "providers=0")
        self.assertEqual(completion_status(no_providers, "framework-apk", external),
                         "unexpected-provider-publication")
        no_providers = no_providers.replace("APK_PROVIDERS_READY pid=4 uid=10000 seq=1 count=1\n", "")
        self.assertEqual(completion_status(no_providers, "framework-apk", external), success)
        self.assertNotEqual(completion_status(no_providers, "framework-apk", package), success)
        path = "data/app/org.example/lib/arm64/libcounter.so"
        native = dict(package, native_demo=True, native="true", inputs={path: "hash"})
        message = ("ANDROID_LOG pid=8589934596 buffer=0 priority=4 tag=bndroid-counter "
                   f"message=COUNTER_JNI_OK uid=10000 library=/{path} base=913440000 wx=1 relro=1\n")
        with_jni = records.replace("ANDROID_LOG pid=8589934596 buffer=0 priority=4", message + "ANDROID_LOG pid=8589934596 buffer=0 priority=4")
        self.assertEqual(completion_status(with_jni, "framework-apk", native), success)
        for old, new in (("relro=1", "relro=0"), ("wx=1", "wx=0"), ("913440000", "913440010"),
                         ("libcounter.so", "other.so"), ("base=913440000", "base=0")):
            self.assertNotEqual(completion_status(with_jni.replace(old, new), "framework-apk", native), success)
        self.assertNotEqual(completion_status(records, "framework-apk", native), success)

        activity = dict(package, activity=True)
        extra = """APK_DISPLAY_INFO id=0 width=720 height=1600 density=320
APK_ACTIVITY_SENT pid=4 uid=10000 seq=1 launcher=org.example.Main
ANDROID_LOG pid=8589934596 buffer=0 priority=4 tag=bndroid-counter message=COUNTER_ACTIVITY_OK package=org.example pid=4 layout=1 started=1
APK_ACTIVITY_STARTED pid=4 uid=10000 seq=1 launcher=org.example.Main display=0 callback_pid=0
"""
        launch = records.replace("phase=6", "phase=8").replace("LINUX_PROPERTY_SET", extra + "LINUX_PROPERTY_SET", 1)
        self.assertEqual(completion_status(launch, "framework-apk", activity), success)
        for old, new in (("layout=1", "layout=0"), ("phase=8", "phase=6"), ("display=0", "display=1"),
                         ("APK_ACTIVITY_STARTED", "MISSING"), ("APK_ACTIVITY_SENT", "MISSING"),
                         ("APK_DISPLAY_INFO", "MISSING"), ("density=320", "density=160")):
            with self.subTest(field=old):
                self.assertNotEqual(completion_status(launch.replace(old, new), "framework-apk", activity), success)
        screen = dict(activity, screen="capture")
        self.assertNotEqual(completion_status(launch, "framework-apk", screen), success)
        preview = launch.replace("APK_ACTIVITY_STARTED ", "APK_ACTIVITY_RESUMED launcher=org.example.Main seq=1\nAPK_ACTIVITY_STARTED ")
        preview = preview.replace("LINUX_PROCESS_EXIT pid=4294967301", """APK_INPUT_CLIENT pid=4 display=0
ANDROID_LOG pid=8589934596 buffer=0 priority=4 tag=bndroid-preview message=PREVIEW_ATTACHED display=0 focus=1
APK_FRAME seq=1 touches=0
APK_FRAME seq=3 touches=1
APK_FRAME seq=5 touches=2
APK_TASK_REJECTED seq=1
APK_TASK_REJECTED seq=1
ANDROID_LOG pid=8589934596 buffer=0 priority=4 tag=bndroid-counter message=COUNTER_TARGETS_CHECKED
APK_TASK_OPEN seq=1 visit=1
ANDROID_LOG pid=8589934596 buffer=0 priority=4 tag=bndroid-preview message=PREVIEW_PARENT_PAUSED
APK_TASK_STEP seq=1 visit=1 step=2
ANDROID_LOG pid=8589934596 buffer=0 priority=4 tag=bndroid-preview message=PREVIEW_PARENT_STOPPED
APK_TASK_STEP seq=1 visit=1 step=3
ANDROID_LOG pid=8589934596 buffer=0 priority=4 tag=bndroid-counter message=COUNTER_DETAILS_OPEN count=1
APK_TASK_STEP seq=1 visit=1 step=4
ANDROID_LOG pid=8589934596 buffer=0 priority=4 tag=bndroid-preview message=PREVIEW_CHILD_ATTACHED
APK_FRAME seq=6 touches=2
ANDROID_LOG pid=8589934596 buffer=0 priority=4 tag=bndroid-preview message=PREVIEW_CHILD_FRAME seq=6
APK_TASK_BACK seq=1 visit=1
APK_TASK_STEP seq=1 visit=1 step=5
ANDROID_LOG pid=8589934596 buffer=0 priority=4 tag=bndroid-preview message=PREVIEW_CHILD_PAUSED
APK_TASK_STEP seq=1 visit=1 step=6
ANDROID_LOG pid=8589934596 buffer=0 priority=4 tag=bndroid-preview message=PREVIEW_CHILD_STOPPED
APK_TASK_STEP seq=1 visit=1 step=7
ANDROID_LOG pid=8589934596 buffer=0 priority=4 tag=bndroid-preview message=PREVIEW_CHILD_DESTROYED
APK_TASK_STEP seq=1 visit=1 step=8
ANDROID_LOG pid=8589934596 buffer=0 priority=4 tag=bndroid-counter message=COUNTER_PARENT_RESUMED count=1
APK_TASK_STEP seq=1 visit=1 step=9
ANDROID_LOG pid=8589934596 buffer=0 priority=4 tag=bndroid-preview message=PREVIEW_PARENT_RESTORED
APK_FRAME seq=7 touches=2
ANDROID_LOG pid=8589934596 buffer=0 priority=4 tag=bndroid-preview message=PREVIEW_PARENT_FRAME seq=7
APK_FRAME seq=9 touches=3
APK_ACTIVITY_BACK seq=1
APK_ACTIVITY_FINISH uid=10000 seq=1 caller_pid=4
ANDROID_LOG pid=8589934596 buffer=0 priority=4 tag=bndroid-preview message=PREVIEW_PAUSED
APK_ACTIVITY_PAUSED uid=10000 seq=1 caller_pid=4
ANDROID_LOG pid=8589934596 buffer=0 priority=4 tag=bndroid-preview message=PREVIEW_STOPPED
APK_ACTIVITY_STOPPED uid=10000 seq=1 caller_pid=0
ANDROID_LOG pid=8589934596 buffer=0 priority=4 tag=bndroid-preview message=PREVIEW_DESTROYED
ANDROID_LOG pid=8589934596 buffer=0 priority=4 tag=bndroid-preview message=PREVIEW_DETACHED display=0
APK_SCREEN_CLOSED pid=5 app_pid=4 frames=9 touches=3
APK_ACTIVITY_DESTROYED uid=10000 seq=1 caller_pid=0
LINUX_PROPERTY_SET name=bndroid.application.ready bytes=8 profile=1
APK_LIFECYCLE_COMPLETE pid=5 app_pid=4 seq=1
LINUX_PROCESS_EXIT pid=4294967301""")
        early = (preview[:preview.index("APK_INPUT_CLIENT ")] +
                 preview[preview.index("APK_ACTIVITY_FINISH "):].replace(
                     "APK_SCREEN_CLOSED pid=5 app_pid=4 frames=9 touches=3",
                     "APK_BEFORE_FRAME pid=5 app_pid=4 attached=0"))
        early = early.replace("phase=8", "phase=9")
        self.assertEqual(completion_status(early, "framework-apk", screen), "apk-closed-before-frame")
        self.assertEqual(completion_status(early.replace("live_file_descriptions=0", "live_file_descriptions=1"),
                                           "framework-apk", screen), "invalid-cleanup-proof")
        preview = preview.replace("fds_submitted=2 fds_delivered=2", "fds_submitted=3 fds_delivered=3")
        self.assertEqual(completion_status(preview, "framework-apk", screen), success)
        hardware = dict(screen, input_devices=True)
        self.assertEqual(completion_status(preview, "framework-apk", hardware), "missing-input-devices")
        input_log = ("APK_INPUT_DEVICE id=0 display=0\nAPK_INPUT_DEVICE id=-1 display=0\n"
                     "ANDROID_LOG pid=8589934596 buffer=0 priority=4 tag=bndroid-preview "
                     "message=PREVIEW_INPUT_READY keyboard=-1 touch=0 display=0\n")
        anchor = "ANDROID_LOG pid=8589934596 buffer=0 priority=4 tag=bndroid-preview message=PREVIEW_ATTACHED"
        devices = preview.replace(anchor, input_log + anchor)
        self.assertEqual(completion_status(devices, "framework-apk", hardware), success)
        for old, new in (("DEVICE id=-1", "DEVICE id=-2"), ("DEVICE id=0", "DEVICE id=-1"),
                         ("PREVIEW_INPUT_READY", "MISSING")):
            self.assertEqual(completion_status(devices.replace(old, new), "framework-apk", hardware),
                             "missing-input-devices")
        viewport = dict(hardware, window_metrics=True)
        self.assertEqual(completion_status(devices, "framework-apk", viewport), "missing-window-metrics")
        from android_window import prefix, METRICS
        app_log = prefix("8589934596", "preview")
        measured = devices.replace(anchor, app_log + METRICS + "0\n" + anchor)
        child = app_log + "PREVIEW_CHILD_ATTACHED"
        measured = measured.replace(child, app_log + METRICS + "1\n" + child)
        self.assertEqual(completion_status(measured, "framework-apk", viewport), success)
        for old, new in (("insets=0", "insets=1"), ("child=1", "child=0"),
                         (app_log + METRICS, prefix("42", "preview") + METRICS)):
            self.assertEqual(completion_status(measured.replace(old, new), "framework-apk", viewport),
                             "missing-window-metrics")
        ack = "APK_TASK_STEP seq=1 visit=1 step=9\n"
        delayed = preview.replace(ack, "").replace("APK_FRAME seq=7", ack + "APK_FRAME seq=7")
        self.assertEqual(completion_status(delayed, "framework-apk", screen), success)
        late = preview.replace(ack, "") + ack
        self.assertEqual(completion_status(late, "framework-apk", screen), "missing-task-navigation")
        prefix = "ANDROID_LOG pid=8589934596 buffer=0 priority=4 tag=bndroid-counter message=COUNTER_"
        begin, end = preview.index("APK_TASK_OPEN "), preview.index("APK_FRAME seq=9")
        first = preview[begin:end].replace(
            prefix + "PARENT_RESUMED",
            "APK_TASK_RESULT seq=1 visit=1\n" + prefix + "RESULT request=42 result=0 count=1\n"
            + prefix + "PARENT_RESUMED")
        second = first.replace("APK_TASK_BACK seq=1 visit=1\n", "").replace("visit=1", "visit=2")
        second = second.replace("request=42 result=0 count=1", "request=43 result=-1 count=2")
        second = second.replace("PARENT_RESUMED count=1", "PARENT_RESUMED count=2")
        second = second.replace("seq=6 touches=2", "seq=10 touches=3").replace("seq=7 touches=2", "seq=12 touches=4")
        second = second.replace("_FRAME seq=6", "_FRAME seq=10").replace("_FRAME seq=7", "_FRAME seq=12")
        both = preview[:begin].replace("APK_TASK_REJECTED seq=1\n", "APK_TASK_REJECTED seq=1\n" * 2)
        both += first + second + preview[end:].replace("seq=9 touches=3", "seq=14 touches=5")
        both = both.replace("frames=9 touches=3", "frames=14 touches=5").replace("version=2", "version=3")
        updated = dict(screen, version=3)
        self.assertEqual(completion_status(both, "framework-apk", updated), success)
        # Visit 2 stays live while two pickers return to it. The second
        # Back must cancel only visit 4 and preserve the previous choice.
        from android_task import navigation_proof
        pick = second.replace("visit=2", "visit=3").replace("DETAILS_OPEN count=1", "STEP_OPEN count=1 caller=details")
        pick = pick.replace("RESULT request=43 result=-1 count=2", "STEP_RESULT request=71 result=-1 step=5")
        pick = pick.replace("PARENT_RESUMED count=2", "DETAILS_RESUMED step=5")
        pick = pick.replace("seq=10", "seq=11").replace("seq=11 touches=3", "seq=11 touches=4")
        pick = pick.replace("seq=12 touches=4", "seq=12 touches=5")
        cancel = pick.replace("visit=3", "visit=4").replace("result=-1", "result=0")
        cancel = cancel.replace("seq=11", "seq=13").replace("seq=12", "seq=14")
        cancel = cancel.replace("touches=4", "touches=6").replace("touches=5", "touches=6")
        close = "APK_TASK_STEP seq=1 visit=4 step=5"
        cancel = cancel.replace(close, "APK_TASK_BACK seq=1 visit=4\n" + close)
        resume = second.replace("count=2", "count=6").replace("seq=12", "seq=15").replace("touches=4", "touches=7")
        close = "APK_TASK_STEP seq=1 visit=2 step=5"
        stack = both.replace(second, resume.replace(close, pick + cancel + close))
        stack = stack.replace("seq=14 touches=5", "seq=16 touches=8")
        self.assertTrue(navigation_proof(stack, "8589934596", "1", 16, 7))
        for old, new in (("visit=4", "visit=3"), ("caller=details", "caller=root"), ("step=5\n", "step=1\n"),
                         ("request=71", "request=43"), ("touches=7", "touches=6"), ("seq=15", "seq=14"),
                         ("PARENT_RESUMED count=6", "PARENT_RESUMED count=1"), ("CHILD_DESTROYED", "MISSING")):
            with self.subTest(field=old):
                self.assertFalse(navigation_proof(stack.replace(old, new), "8589934596", "1", 16, 7))
        policy = dict(catalog, activity=True, screen="capture")
        with_policy = both.replace("version=3", "version=4").replace(
            f"sha256={package['sha256']}\n", f"sha256={package['sha256']} signers={signer} features=3\n"
        ).replace("provider_query=1", "provider_query=1 identity=1 signatures=1 resolver=1 camera_denied=1 features=3")
        self.assertNotEqual(completion_status(with_policy, "framework-apk", policy), success)
        callback = prefix + "PERMISSION_RESULT request=19 denied=1 async=1\n"
        with_policy = with_policy.replace("APK_FRAME seq=1 touches=0", callback + "APK_FRAME seq=1 touches=0")
        self.assertEqual(completion_status(with_policy, "framework-apk", policy), success)
        for wrong in [callback * 2, callback.replace("async=1", "async=0"), callback.replace("denied=1", "denied=0"),
                      callback.replace("8589934596", "4294967300")]:
            self.assertNotEqual(completion_status(with_policy.replace(callback, wrong), "framework-apk", policy), success)
        for old, new in (("request=43", "request=42"), ("result=-1", "result=0"),
                         ("RESULT seq=1 visit=2", "RESULT seq=1 visit=1"),
                         ("PARENT_RESUMED count=2", "PARENT_RESUMED count=1"),
                         ("step=8", "step=9"), ("touches=4", "touches=3")):
            with self.subTest(field=old):
                self.assertNotEqual(completion_status(both.replace(old, new), "framework-apk", updated), success)
        crash = "ANDROID_LOG pid=8589934596 buffer=4 priority=6 tag=AndroidRuntime message=FATAL EXCEPTION: main\n"
        self.assertEqual(completion_status(preview + crash, "framework-apk", screen), "apk-runtime-crash")
        fault = "ANDROID_LOG pid=8589934596 buffer=0 priority=7 tag=GraphicBufferMapper message=gralloc-mapper is missing\n"
        self.assertEqual(completion_status(preview + fault, "framework-apk", screen), "apk-native-failure")
        for old, new in (("APK_FRAME seq=1", "APK_FRAME seq=2"), ("frames=9", "frames=0"),
                         ("fds_delivered=3", "fds_delivered=2"), ("touches=1", "touches=0"),
                         ("APK_ACTIVITY_RESUMED", "MISSING"), ("touches=3", "touches=1"),
                         ("APK_TASK_REJECTED", "MISSING"), ("step=8", "step=5"),
                         ("COUNTER_DETAILS_OPEN count=1", "COUNTER_DETAILS_OPEN count=0"),
                         ("PREVIEW_PARENT_RESTORED", "MISSING"), ("PREVIEW_CHILD_FRAME seq=6", "PREVIEW_CHILD_FRAME seq=3"),
                         ("COUNTER_PARENT_RESUMED count=1", "COUNTER_PARENT_RESUMED count=0"),
                         ("APK_INPUT_CLIENT pid=4", "APK_INPUT_CLIENT pid=3"),
                         ("PREVIEW_ATTACHED", "MISSING"), ("PREVIEW_DETACHED", "MISSING"),
                         ("APK_ACTIVITY_BACK seq=1", "APK_ACTIVITY_BACK seq=2"),
                         ("APK_ACTIVITY_FINISH", "MISSING"), ("PREVIEW_PAUSED", "MISSING"),
                         ("APK_ACTIVITY_PAUSED uid=10000 seq=1 caller_pid=4", "APK_ACTIVITY_PAUSED uid=10000 seq=1 caller_pid=0"),
                         ("PREVIEW_STOPPED", "MISSING"), ("APK_ACTIVITY_STOPPED", "MISSING"),
                         ("PREVIEW_DESTROYED", "MISSING"), ("APK_ACTIVITY_DESTROYED", "MISSING"),
                         ("ready bytes=8", "ready bytes=0"), ("APK_LIFECYCLE_COMPLETE pid=5", "APK_LIFECYCLE_COMPLETE pid=3"),
                         ("APK_SCREEN_CLOSED pid=5", "APK_SCREEN_CLOSED pid=6")):
            with self.subTest(field=old):
                self.assertNotEqual(completion_status(preview.replace(old, new), "framework-apk", screen), success)

        removed = ("ANDROID_LOG pid=8589934596 buffer=0 priority=4 tag=bndroid-preview "
                   "message=PREVIEW_STOPPED_REMOVED depth=1\n")
        retired = preview.replace("APK_ACTIVITY_FINISH ", removed + "APK_ACTIVITY_FINISH ")
        self.assertEqual(completion_status(retired, "framework-apk", screen), success)
        missing = retired.replace("PREVIEW_STOPPED\n", "PREVIEW_OTHER\n")
        self.assertEqual(completion_status(missing, "framework-apk", screen), "missing-activity-finish")
        out_of_order = preview.replace("PREVIEW_PAUSED", "SWAP").replace(
            "PREVIEW_STOPPED", "PREVIEW_PAUSED").replace("SWAP", "PREVIEW_STOPPED")
        self.assertEqual(completion_status(out_of_order, "framework-apk", screen), "invalid-apk-order")
        self.assertEqual(completion_status(preview + "APK_ACTIVITY_DESTROYED uid=10000 seq=1 caller_pid=0\n",
                                           "framework-apk", screen), "missing-activity-finish")

    def test_service_bridge_requires_restart_authority_and_all_process_owners(self):
        provider = "RUNTIME_SERVICE_READY pid=3 uid=1001 instance=100\nRUNTIME_SERVICE_STOPPED instance=100\nRUNTIME_SERVICE_READY pid=3 uid=1001 instance=200\n"
        controller = "SERVICE_BRIDGE_CONTROLLER_OK pid=5 uid=1002 instance=100 control=authorized\n"
        client = "SERVICE_BRIDGE_CLIENT_OK pid=4 uid=10000 first=100 second=200 facts=1 identity=1 add_denied=1 stop_denied=1 malformed=1 death=1 stale=1 rediscovery=1 daemon_ready=1\n"
        binder = "LINUX_BINDER_OK opened=5 closed=5 submitted=12 replied=12 security_contexts=8 deaths=2 connections=0 transactions=0 buffers=0 nodes=0 references=0 call_frames=0 pending_fds=0\n"
        poll = "LINUX_POLL_OK eventfds=1 epolls=1 external=5 timers=1 closed=8 external_delivered=3 live=0 watches=0\n"
        processes = "".join(f"LINUX_PROCESS_EXIT pid={4294967296 + pid} code=0 native_handles=0\n" for pid in (3, 4, 5))
        processes += "LINUX_THREADS_OK created=2 reaped=2 live=0 waiting=0\n"
        proof = PROOF.replace("native_processes=2 native_exits=2 native_reaped=2", "native_processes=5 native_exits=3 native_killed=2 native_reaped=5")
        log = provider + controller + client + binder + poll + processes + proof
        self.assertEqual(completion_status(log, "framework-bridge"), "framework-bridge-passed")
        for old, new, expected in (
                ("instance=200", "instance=100", "invalid-provider-restart-proof"),
                ("control=authorized", "control=denied", "missing-service-control-proof"),
                ("stop_denied=1", "stop_denied=0", "missing-service-client-proof"),
                ("second=200", "second=100", "missing-service-client-proof"),
                ("pid=4294967301", "pid=4294967302", "invalid-service-owner-proof"),
                ("security_contexts=8", "security_contexts=0", "missing-service-bridge-transport-proof"),
                ("deaths=2", "deaths=0", "missing-service-bridge-transport-proof"),
                ("native_killed=2", "native_killed=0", "invalid-cleanup-proof"),
                ("nodes=0", "nodes=1", "invalid-service-binder-proof"),
                ("instance=200", "instance=bad", "invalid-service-bridge-record")):
            self.assertEqual(completion_status(log.replace(old, new), "framework-bridge"), expected)
        self.assertEqual(completion_status(log + controller, "framework-bridge"), "invalid-service-bridge-record")
        java_client = "ANDROID_LOG pid=4294967300 buffer=0 priority=4 tag=bndroid-service message=" + client.replace("SERVICE_BRIDGE_CLIENT_OK", "FRAMEWORK_SERVICE_CLIENT_OK").rstrip() + " looper=1\n"
        stages = "".join("ANDROID_LOG pid=4294967300 buffer=0 priority=4 tag=bndroid-service message=FRAMEWORK_SERVICE_STAGE " + stage + "\n" for stage in ("snapshot", "authority", "death"))
        shutdown = "ANDROID_LOG pid=4294967300 buffer=0 priority=3 tag=AndroidRuntime message=Shutting down VM\n"
        managed = log.replace(client, java_client + stages + shutdown)
        self.assertEqual(completion_status(managed, "framework-client"), "framework-client-passed")
        for old, new, expected in (
                ("looper=1", "looper=0", "missing-framework-service-proof"),
                (stages, "", "missing-framework-service-proof"),
                ("\nANDROID_LOG pid=4294967300 buffer=0 priority=4 tag=bndroid-service message=FRAMEWORK_SERVICE_STAGE authority", "\naudit without newline ANDROID_LOG pid=4294967300 buffer=0 priority=4 tag=bndroid-service message=FRAMEWORK_SERVICE_STAGE authority", "missing-framework-service-proof"),
                ("ANDROID_LOG pid=4294967300", "ANDROID_LOG pid=4294967301", "missing-framework-service-proof"),
                (shutdown, "", "missing-framework-shutdown-proof"),
                (java_client, client, "missing-service-client-proof")):
            self.assertEqual(completion_status(managed.replace(old, new), "framework-client"), expected)

    def test_launch_requires_both_identities_ppoll_timers_and_cleanup(self):
        timers = "LAUNCH_TIMERS_OK periodic=1 absolute=1 poll=1 lifetime=1 interrupted=1\n"
        select = "LAUNCH_SELECT_OK sets=2 invalid=1 timeout=1 timer_wake=1 remaining=1 interrupted=1 restored=1\n"
        ppoll = "LAUNCH_PPOLL_OK invalid=1 ignored=1 timer_wake=1 timeout=1\n"
        identities = "".join(f"LAUNCH_IDENTITY_OK role={role} uid={uid} gid={uid} auxv=1 signals=1 binder=1 authority=1\n" for role, uid in (("system", 1000), ("app", 10000)))
        binder = "LINUX_BINDER_OK opened=2 closed=2 submitted=1 replied=1 connections=0 transactions=0 buffers=0 nodes=0 references=0 call_frames=0 pending_fds=0\n"
        poll = "LINUX_POLL_OK eventfds=2 epolls=2 external=2 timers=12 closed=18 ready=4 cancelled=4 live=0 watches=0\n"
        signals = "LINUX_SIGNALS_OK delivered=6 returned=6 pending=0\n"
        policy = "LAUNCH_POLICY_OK context=1 find=1 add_authority=1 unknown_denied=1 property_authority=1 shared_property=1\n"
        binder = binder.rstrip("\n") + " security_contexts=1\n"
        log = policy * 2 + timers * 2 + ppoll * 2 + select * 2 + identities + binder + poll + signals + PROCESS + PROOF
        self.assertEqual(completion_status(log, "framework-identities"), "framework-identities-passed")
        for old, new, expected in ((ppoll, "", "missing-ppoll-proof"),
                                   (select, "", "missing-select-proof"),
                                   ("restored=1", "restored=0", "missing-select-proof"),
                                   (policy, "", "missing-native-policy-proof"),
                                   ("security_contexts=1", "security_contexts=0", "missing-binder-security-proof"),
                                   ("role=app uid=10000", "role=app uid=1000", "missing-distinct-identity-proof"),
                                   ("pending_fds=0", "pending_fds=1", "invalid-service-binder-proof"),
                                   ("closed=18", "closed=17", "invalid-service-poll-proof"),
                                   ("ready=4", "ready=0", "invalid-launch-timer-proof")):
            self.assertEqual(completion_status(log.replace(old, new), "framework-identities"), expected)

    def test_service_success_requires_real_daemon_loop_and_distinct_forced_shutdown(self):
        marker = "SERVICE_MANAGER_CLIENT_OK upstream=1 lookup=1 ping=1 uid=10000\n"
        binder = "LINUX_BINDER_OK opened=2 closed=2 submitted=2 replied=2 connections=0 transactions=0 buffers=0 nodes=0 references=0 call_frames=0 pending_fds=0\n"
        poll = "LINUX_POLL_OK eventfds=1 epolls=1 external=2 timers=1 closed=5 external_delivered=2 live=0 watches=0\n"
        processes = PROCESS.replace("LINUX_PROCESS_EXIT pid=4294967298 code=0 native_handles=0\n", "")
        proof = PROOF.replace("native_exits=2", "native_exits=1 native_killed=1")
        binder = binder.rstrip("\n") + " security_contexts=2\n"
        log = "SERVICE_MANAGER_POLICY_OK ready=1 spoof_denied=1 unknown_service_denied=1\n" + marker + binder + poll + processes + proof
        self.assertEqual(completion_status(log, "framework-services"), "framework-services-passed")
        for old, new, expected in (("native_killed=1", "native_killed=0", "invalid-cleanup-proof"),
                                   ("SERVICE_MANAGER_POLICY_OK", "REMOVED", "missing-native-policy-proof"),
                                   ("security_contexts=2", "security_contexts=0", "missing-binder-security-proof"),
                                   ("external_delivered=2", "external_delivered=0", "missing-upstream-service-loop-proof"),
                                   (marker, "SERVICE_MANAGER_CLIENT_TIMEOUT\n", "missing-service-launch-proof")):
            self.assertEqual(completion_status(log.replace(old, new), "framework-services"), expected)

    def test_poll_requires_real_waits_signals_and_complete_lifetime_cleanup(self):
        marker = "POLL_NATIVE_OK counter=1 semaphore=1 epoll=1 vectors=1 nested=1 lifetime=1 race=1 signals=1 timeout=1 pending_exit=1\n"
        poll = "LINUX_POLL_OK eventfds=28 epolls=14 closed=42 reads=34 writes=42 delivered=26 controls=26 blocked=30 ready=16 expired=4 cancelled=10 live=0 watches=0\n"
        signals = "LINUX_SIGNALS_OK delivered=8 returned=8 interrupted=8 pending=0\n"
        log = marker * 2 + poll + signals + PROCESS.replace("created=2 reaped=2", "created=20 reaped=20") + PROOF
        self.assertEqual(completion_status(log, "poll"), "poll-passed")
        for old, new, expected in (("watches=0", "watches=1", "invalid-poll-cleanup"),
                                   ("closed=42", "closed=41", "invalid-poll-cleanup"),
                                   ("expired=4", "expired=0", "missing-poll-transport-proof"),
                                   ("cancelled=10", "cancelled=0", "missing-poll-transport-proof"),
                                   ("returned=8", "returned=7", "invalid-poll-signal-proof"),
                                   ("closed=42", "closed=invalid", "invalid-poll-record")):
            self.assertEqual(completion_status(log.replace(old,new), "poll"), expected)
        self.assertEqual(completion_status(log+poll, "poll"), "invalid-poll-record")
        self.assertNotEqual(completion_status(log.replace(marker,"",1), "poll"), "poll-passed")

    def test_binder_requires_cross_process_transport_signal_and_cleanup_proof(self):
        client = "BINDER_CLIENT_OK identity=1 reply=1 oneway=3 death=1 interrupted=1 fd_reuse=1 readonly=1\n"
        server = "BINDER_SERVER_OK identity=1 reply=1 oneway=3 receive_pool=1 readonly=1 domains=3\n"
        binder = "LINUX_BINDER_OK opened=5 closed=5 submitted=25 replied=14 oneway=6 failed=16 deaths=3 connections=0 transactions=0 buffers=0 nodes=0 references=0 call_frames=0 pending_fds=0 fds_submitted=11 fds_delivered=5 fd_install_failures=2 objects=8 reference_events=14 nested=2 max_depth=3 first_sender=4294967298 first_receiver=8589934594 flush_returns=1\n"
        signals = "LINUX_SIGNALS_OK delivered=5 returned=5 interrupted=1 pending=0\n"
        objects = "BINDER_OBJECT_CLIENT_OK export=2 handles=2 roundtrip=1 malformed=3 deaths=2 refs=1\nBINDER_OBJECT_SERVER_OK export=2 callback=1 nested=2 per_node_oneway=1 refs=1\n"
        fds = "BINDER_FD_CLIENT_OK shared=1 offset=1 cloexec=1 truncate=1 regrow=1 seals=1 full=1 peer_exit=1 poll=1 cow=1\nBINDER_FD_SERVER_OK accept=1 capture=1 full=1 copy_fault=1 cross_process_maps=1 poll=1 cow=1\n"
        poll = "LINUX_POLL_OK external=5 external_delivered=2 epolls=4 eventfds=1 closed=10 live=0 watches=0\n"
        paging = "LINUX_PAGING_OK discarded=2 cow=4 cow_usercopy=0\n"
        log = client + server + objects + binder + fds + paging + poll + signals + PROCESS.replace("created=2 reaped=2", "created=3 reaped=3") + PROOF
        self.assertEqual(completion_status(log, "binder"), "binder-passed")
        for old, new, expected in (("connections=0", "connections=1", "invalid-binder-cleanup"),
                                   ("replied=14", "replied=0", "missing-binder-transport-proof"),
                                   ("first_receiver=8589934594", "first_receiver=4294967298", "invalid-binder-process-identity"),
                                   ("returned=5", "returned=2", "invalid-binder-signal-proof"),
                                   ("cow=4", "cow=3", "invalid-binder-cow-proof"),
                                   ("discarded=2", "discarded=0", "invalid-binder-cow-proof"),
                                   ("submitted=25", "submitted=oops", "invalid-binder-record")):
            self.assertEqual(completion_status(log.replace(old,new), "binder"), expected)
        for old, new in (("nodes=0", "nodes=1"), ("references=0", "references=1")):
            self.assertEqual(completion_status(log.replace(old, new), "binder"), "invalid-binder-cleanup")
        for key in ("objects=8", "reference_events=14", "fds_delivered=5", "fd_install_failures=2"):
            self.assertEqual(completion_status(log.replace(key, key.split("=")[0] + "=0"), "binder"), "missing-binder-transport-proof")
        self.assertEqual(completion_status(log.replace(objects, ""), "binder"), "missing-binder-object-proof")
        self.assertEqual(completion_status(log+objects, "binder"), "missing-binder-object-proof")
        self.assertEqual(completion_status(log.replace(fds,""), "binder"), "missing-binder-fd-proof")
        self.assertEqual(completion_status(log+fds, "binder"), "missing-binder-fd-proof")
        self.assertEqual(completion_status(log.replace("pending_fds=0","pending_fds=1"), "binder"), "invalid-binder-cleanup")
        self.assertEqual(completion_status(log.replace("external_delivered=2","external_delivered=0"), "binder"), "missing-binder-poll-proof")
        self.assertEqual(completion_status(log.replace("closed=10","closed=9"), "binder"), "invalid-binder-poll-cleanup")
        self.assertEqual(completion_status(log+binder, "binder"), "invalid-binder-record")
        self.assertEqual(completion_status(log.replace(server,""), "binder"), "missing-binder-process-proof")

    def test_memfd_needs_both_processes_fault_returns_and_zero_live_resources(self):
        marker = "ART_MEMFD_OK aliases=1 code=1 truncate=1 seals=1 lifetime=1 wx=1 cow=1 usercopy=1 discard=1\n"
        signals = "LINUX_SIGNALS_OK delivered=8 returned=8 interrupted=0 pending=0\n"
        paging = "LINUX_PAGING_OK discarded=6 cow=10 cow_usercopy=4\n"
        log = marker * 2 + signals + paging + PROCESS + PROOF
        for before, after in [(paging, ""), ("cow=10", "cow=9"), ("cow_usercopy=4", "cow_usercopy=3"),
                              ("discarded=6", "discarded=5")]:
            self.assertEqual(completion_status(log.replace(before, after), "memfd"), "invalid-memfd-cow-proof")
        self.assertEqual(completion_status(log, "memfd"), "memfd-passed")
        for old, new in (("returned=8", "returned=7"), ("delivered=8", "delivered=0"), ("pending=0", "pending=1")):
            self.assertEqual(completion_status(log.replace(old, new), "memfd"), "invalid-memfd-fault-proof")
        self.assertNotEqual(completion_status(log.replace("wx=1", "wx=0"), "memfd"), "memfd-passed")
        for peak in ("1000", "40000"):
            self.assertEqual(completion_status(log.replace("peak_anonymous_pages=17000", "peak_anonymous_pages=" + peak), "memfd"), "invalid-memfd-backing-proof")
        self.assertEqual(completion_status(log.replace("live_anonymous_pages=0", "live_anonymous_pages=1"), "memfd"), "invalid-cleanup-proof")

    def test_framework_requires_both_native_operations_and_authenticated_process_logs(self):
        def messages(pid):
            return "".join(f"ANDROID_LOG pid={pid} buffer=0 priority=4 tag=bndroid-framework message={message}\n"
                           for message in ("FRAMEWORK_STAGE parcel", "FRAMEWORK_STAGE wake", "FRAMEWORK_STAGE looper",
                                           "FRAMEWORK_MAIN_OK parcel=1 bundle=1 looper=1 delayed=1 wake=1")) + f"ANDROID_LOG pid={pid} buffer=0 priority=3 tag=AndroidRuntime message=Shutting down VM \n"
        poll = "LINUX_POLL_OK eventfds=2 epolls=2 closed=4 reads=2 writes=2 delivered=2 blocked=2 ready=2 live=0 watches=0\n"
        binder = "LINUX_BINDER_OK opened=4 closed=4 connections=0 transactions=0 buffers=0 nodes=0 references=0 call_frames=0 pending_fds=0 flush_returns=2\n"
        log = messages(4294967298) + messages(8589934594) + PROCESS + PROOF + poll + binder
        self.assertEqual(completion_status(log, "framework"), "framework-passed")
        self.assertEqual(completion_status(log.replace("FRAMEWORK_STAGE looper", "wrong-stage"), "framework"), "missing-framework-stage")
        self.assertEqual(completion_status(log.replace("FRAMEWORK_STAGE wake", "wrong-stage"), "framework"), "missing-framework-stage")
        self.assertEqual(completion_status(log.replace("blocked=2", "blocked=0"), "framework"), "missing-framework-wake-proof")
        self.assertEqual(completion_status(log.replace("flush_returns=2", "flush_returns=0"), "framework"), "missing-framework-shutdown-proof")
        self.assertEqual(completion_status(log.replace("closed=4", "closed=3"), "framework"), "missing-framework-shutdown-proof")
        self.assertEqual(completion_status(log.replace("Shutting down VM", "unproven"), "framework"), "missing-framework-shutdown-proof")
        self.assertEqual(completion_status(log + "Warning: VM did not shut down cleanly\n", "framework"), "missing-framework-shutdown-proof")
        self.assertEqual(completion_status(log.replace("ANDROID_LOG pid=8589934594", "ANDROID_LOG pid=13"), "framework"), "invalid-process-proof")
        self.assertNotEqual(completion_status(HELP * 2 + PROCESS + PROOF, "framework"), "framework-passed")
        self.assertNotEqual(completion_status(HELP * 2 + PROCESS + PROOF, "framework-help"), "framework-help-passed")
        help_records = ""
        for pid in (4294967298, 8589934594):
            for priority, tag, message in ((3, "AndroidRuntime", ">>>>>> START com.android.internal.os.RuntimeInit uid 10000 <<<<<< "),
                                           (4, "vm-printf", "dalvikvm: [options] class [argument ...] "),
                                           (4, "AndroidRuntime", "VM exiting with result code 0.")):
                help_records += f"ANDROID_LOG pid={pid} buffer=0 priority={priority} tag={tag} message={message}\n"
        self.assertEqual(completion_status(help_records + PROCESS + PROOF, "framework-help"), "framework-help-passed")
        self.assertEqual(completion_status(help_records.replace("VM exiting with result code 0.", "wrong-exit") + PROCESS + PROOF, "framework-help"), "missing-framework-frontend-proof")
        properties = "ART_PROPERTIES_OK bionic_reader=1 callback=1 enumerate=1 wait=1 immutable=1\n"
        property_process = PROCESS.replace("live=0 waiting=0", "live=0 waiting=0 waits=2 timeouts=2")
        self.assertEqual(completion_status(properties * 2 + property_process + PROOF, "properties"), "properties-passed")
        self.assertEqual(completion_status(properties * 2 + PROCESS + PROOF, "properties"), "missing-property-wait-proof")
        self.assertNotEqual(completion_status(properties + PROCESS + PROOF, "properties"), "properties-passed")

    def test_managed_workload_requires_all_stages_and_real_reclaim_and_thread_cleanup(self):
        marker="ART_MANAGED_OK java_threads=3 monitors=1 interrupt=1 gc=1 jni=1 native_thread=1 clocks=1\n"
        marker+="ART_APK_INPUT_OK dex=apk native=apk namespace=isolated\n"
        stages="".join("ART_MANAGED_STAGE "+stage+"\n" for stage in ("clocks","threads","gc","jni"))
        log=(marker+stages)*2+PROCESS.replace("created=2 reaped=2", "created=20 reaped=20")+PROOF+PAGING
        self.assertEqual(completion_status(log,"managed"),"managed-passed")
        self.assertEqual(completion_status(log.replace("native=apk","native=file"),"managed"),"missing-apk-input-proof")
        self.assertEqual(completion_status(log.replace("ART_MANAGED_STAGE jni\n",""),"managed"),"missing-managed-stage")
        self.assertEqual(completion_status(log.replace("demand_zero=3000","demand_zero=0"),"managed"),"invalid-managed-runtime-proof")
        memory=MEMORY*2+LOGS+PROCESS+PROOF+PAGING
        self.assertEqual(completion_status(memory,"memory"),"memory-passed")
        self.assertEqual(completion_status(memory.replace("discarded=5000","discarded=0"),"memory"),"invalid-paging-proof")
        self.assertEqual(completion_status(memory.replace("fixed=1", "fixed=0"),"memory"),"missing-fixed-remap-proof")
    def test_signal_proof_requires_returns_and_complete_thread_cleanup(self):
        log=SIGNALS*2+PROCESS+PROOF+SIGNAL_PROOF
        self.assertEqual(completion_status(log,"signals"),"signals-passed")
        self.assertEqual(completion_status(log.replace("requeue=1", "requeue=0"),"signals"),"missing-sync-proof")
        for bad in ("returned=29","pending=1"):
            original="returned=30" if bad.startswith("returned") else "pending=0"
            self.assertEqual(completion_status(log.replace(original,bad),"signals"),"invalid-signal-proof")

    def test_bad_signal_frames_require_the_expected_fault_and_all_resource_cleanup(self):
        log=("SIGNAL_BAD_FRAME_ARMED\nLINUX_SIGNAL_FATAL pid=42 tid=2 signal=11\nLINUX_USER_FAULT pid=42 reason=4\n"
             "LINUX_THREADS_FAILURE_CLEANUP created=0 reaped=0 live=0 waiting=0\nLINUX_SIGNALS_OK delivered=1 returned=0 pending=0\n"
             "LINUX_RUNTIME_FAILURE_CLEANUP live_processes=1 faulted=1 reaped=1 live_pages=0 live_tables=0 live_files=0\n")
        self.assertEqual(signal_failure_status(log,"signal-bad-frame"),"signal-bad-frame-passed")
        self.assertIsNone(signal_failure_status(log.rstrip(),"signal-bad-frame"))
        for old,new in (("reason=4","reason=2"),("live_pages=0","live_pages=1"),("pending=0","pending=1"),("faulted=1","faulted=0"),("pid=42 reason","pid=43 reason")):
            self.assertEqual(signal_failure_status(log.replace(old,new),"signal-bad-frame"),"invalid-signal-containment")
        self.assertEqual(signal_failure_status(log+"LINUX_SIGNAL_FATAL pid=42 tid=2 signal=11\n","signal-bad-frame"),"invalid-signal-containment")
    def test_frontend_cannot_pass_managed_gate(self):
        log = HELP * 2 + PROCESS + PROOF
        self.assertEqual(completion_status(log, "help"), "help-passed")
        self.assertEqual(completion_status(log, "java"), "exited-without-expected-proof")

    def test_managed_and_memory_results_need_their_own_markers(self):
        for mode, marker in (("java", JAVA), ("memory", MEMORY)):
            self.assertEqual(completion_status(marker * 2 + LOGS + PROCESS + PROOF + PAGING, mode), mode + "-passed")
            self.assertNotEqual(completion_status(marker + PROCESS + PROOF, mode), mode + "-passed")

    def test_incomplete_or_duplicate_uart_record_is_not_success(self):
        log = HELP * 2 + PROCESS
        self.assertIsNone(completion_status(log + PROOF.rstrip(), "help"))
        self.assertEqual(completion_status(log + PROOF * 2, "help"), "invalid-record")

    def test_leaked_resources_reject_success(self):
        for key in ("live_anonymous_pages", "live_anonymous_tables", "live_file_descriptions", "native_handles"):
            log = HELP * 2 + PROCESS + PROOF.replace(key + "=0", key + "=1")
            self.assertEqual(completion_status(log, "help"), "invalid-cleanup-proof")
        self.assertEqual(completion_status(HELP * 2 + PROCESS.replace("reaped=2", "reaped=1") + PROOF, "help"), "invalid-thread-proof")

    def test_repeated_pid_or_insufficient_memory_coverage_is_rejected(self):
        self.assertEqual(completion_status(HELP * 2 + PROCESS.replace("8589934594", "4294967298") + PROOF, "help"), "invalid-process-proof")
        self.assertEqual(completion_status(MEMORY * 2 + LOGS + PROCESS + PROOF.replace("17000", "100") + PAGING, "memory"), "invalid-memory-proof")

    def test_prefixed_markers_and_misattributed_logs_cannot_claim_success(self):
        self.assertEqual(completion_status(("ANDROID_LOG message=" + JAVA) * 2 + PROCESS + PROOF, "java"), "exited-without-expected-proof")
        self.assertEqual(completion_status(MEMORY * 2 + LOGS.replace("8589934594", "4294967298") + PROCESS + PROOF + PAGING, "memory"), "missing-log-proof")


if __name__ == "__main__":
    unittest.main()
