//! Produce the two system task snapshots with the target framework's
//! Parcelable writers. Only the live activity names, depth, timestamp
//! and task description change between requests.
use super::*;

const COMPONENT: &str = "Landroid/content/ComponentName;";
const TOKEN: &str = "Landroid/window/WindowContainerToken;";
const COUNT: i32 = 0x35c9_2a16;
const TIME: i64 = 0x70da_817c_45b1_d2a9;

impl Task<'_, '_, '_> {
    pub(super) fn window_configuration(&self) -> Result<Obj> {
        let vm = self.target.vm;
        let config = display::configuration(vm, self.spec)?;
        let bounds = display::bounds(vm)?;
        let window = vm.field(
            &config,
            "windowConfiguration",
            "Landroid/app/WindowConfiguration;",
        )?;
        for method in ["setBounds", "setAppBounds", "setMaxBounds"] {
            vm.void(&window, method, "(Landroid/graphics/Rect;)V", &[o(&bounds)])?
        }
        vm.void(&window, "setWindowingMode", "(I)V", &[n(1)])?;
        Ok(config)
    }

    pub(super) fn recent(&self, pkg: &Installed, entry: &Obj) -> Result<()> {
        let vm = self.target.vm;
        let config = self.window_configuration()?;
        let device = vm.empty("android/content/pm/ConfigurationInfo")?;
        for (field, source) in [
            ("reqTouchScreen", "touchscreen"),
            ("reqKeyboardType", "keyboard"),
            ("reqNavigation", "navigation"),
        ] {
            vm.set_num(&device, field, vm.num(&config, source)?)?;
        }
        vm.set_num(
            &device,
            "reqInputFeatures",
            vm.constant(
                "android/content/pm/ConfigurationInfo",
                "INPUT_FEATURE_HARD_KEYBOARD",
            )?,
        )?;
        vm.set_num(&device, "reqGlEsVersion", 2 << 16)?;
        self.target.item(&device)?;

        let token = vm.factory(
            "android/window/IWindowContainerToken$Stub",
            "asInterface",
            "(Landroid/os/IBinder;)Landroid/window/IWindowContainerToken;",
            &[o(&self.container)],
        )?;
        let window = vm.construct(
            "android/window/WindowContainerToken",
            "(Landroid/window/IWindowContainerToken;)V",
            &[o(&token)],
        )?;
        // RunningTaskInfo has no persistentId. Ask each real Parcelable
        // writer for its own header and token-bearing tail.
        for (class, recent) in [
            ("android/app/ActivityManager$RecentTaskInfo", true),
            ("android/app/ActivityManager$RunningTaskInfo", false),
        ] {
            let info = vm.empty(class)?;
            if recent {
                vm.set_num(&info, "persistentId", 1)?;
            }
            for key in ["id", "taskId", "topActivityType"] {
                vm.set_num(&info, key, 1)?;
            }
            vm.set_num(&info, "displayId", 0)?;
            vm.set_num(&info, "userId", 0)?;
            vm.set_num(&info, "effectiveUid", vm.num(&pkg.app, "uid")?)?;
            vm.set_flag(&info, "isRunning", true)?;
            vm.set(&info, "baseIntent", "Landroid/content/Intent;", nil())?;
            for key in [
                "baseActivity",
                "topActivity",
                "origActivity",
                "realActivity",
            ] {
                vm.set(&info, key, COMPONENT, nil())?;
            }
            vm.set_num(&info, "numActivities", COUNT)?;
            vm.set(&info, "lastActiveTime", "J", long(TIME))?;
            vm.set(
                &info,
                "taskDescription",
                "Landroid/app/ActivityManager$TaskDescription;",
                nil(),
            )?;
            vm.set(&info, "token", TOKEN, o(&window))?;
            let current = vm.field(
                &info,
                "configuration",
                "Landroid/content/res/Configuration;",
            )?;
            vm.void(
                &current,
                "setTo",
                "(Landroid/content/res/Configuration;)V",
                &[o(&config)],
            )?;
            for visible in [false, true] {
                for key in ["isFocused", "isVisible", "isVisibleRequested"] {
                    vm.set_flag(&info, key, visible)?;
                }
                // Check the complete patch region against the actual writer,
                // including all nullable markers, before publishing any records.
                let parcel = Wire::new(vm)?;
                parcel.typed(&info)?;
                parcel.seek(0)?;
                for value in [
                    1, // object present
                    1, // id
                    1, // persistentId in RecentTaskInfo only
                    0,
                    1,
                    vm.num(&pkg.app, "uid")?,
                    0,
                    1,
                    0,
                    -1,
                    -1,
                    -1,
                    -1,
                    COUNT,
                ]
                .into_iter()
                .enumerate()
                .filter_map(|(i, v)| (recent || i != 2).then_some(v))
                {
                    ensure!(
                        vm.int(&parcel.obj, "readInt", "()I", &[])? == value,
                        "unexpected task header"
                    );
                }
                ensure!(
                    vm.long(&parcel.obj, "readLong", "()J", &[])? == TIME
                        && vm.int(&parcel.obj, "readInt", "()I", &[])? == 0,
                    "unexpected task fields"
                );
                self.target.int(parcel.size()?)?;
                self.target.append(&parcel, 0, parcel.size()?)?;
            }
        }
        // Expose the original launch target without the caller's extras.
        let base = vm.object(entry, "cloneFilter", "()Landroid/content/Intent;", &[])?;
        let exclude = vm.constant(INTENT, "FLAG_ACTIVITY_EXCLUDE_FROM_RECENTS")?;
        add_flags(vm, &base, vm.int(entry, "getFlags", "()I", &[])? & !exclude)?;
        self.target.item(&base)?;
        add_flags(vm, &base, exclude)?;
        self.target.item(&base)
    }
}
