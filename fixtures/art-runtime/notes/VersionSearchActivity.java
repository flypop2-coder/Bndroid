package org.bndroid.notes;

import android.app.Activity;
import android.app.appsearch.AppSearchBatchResult;
import android.app.appsearch.AppSearchManager;
import android.app.appsearch.AppSearchSchema;
import android.app.appsearch.AppSearchSession;
import android.app.appsearch.BatchResultCallback;
import android.app.appsearch.GenericDocument;
import android.app.appsearch.GetByDocumentIdRequest;
import android.app.appsearch.PutDocumentsRequest;
import android.app.appsearch.SearchResult;
import android.app.appsearch.SearchResults;
import android.app.appsearch.SearchSpec;
import android.app.appsearch.SetSchemaRequest;
import android.content.Intent;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.os.Bundle;
import android.text.InputFilter;
import android.text.InputType;
import android.text.TextUtils;
import android.util.Log;
import android.view.Gravity;
import android.view.WindowInsets;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputMethodManager;
import android.widget.EditText;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;

import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.Executor;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;

import static android.view.ViewGroup.LayoutParams.MATCH_PARENT;
import static android.view.ViewGroup.LayoutParams.WRAP_CONTENT;

/** SQLite remains authoritative. Rebuild a private full-text index on demand. */
public final class VersionSearchActivity extends Activity {
    private static final String TAG = "bndroid-notes";
    private static final String TYPE = "Revision", SPACE = "notes", BODY = "body";
    private static final int INK = 0xff223f3c, MUTED = 0xff6d695e, GREEN = 0xff175c50;
    private final ExecutorService worker = Executors.newSingleThreadExecutor();
    private final Executor ui = this::runOnUiThread;
    private final List<GenericDocument> matches = new ArrayList<>();
    private AppSearchSession session;
    private SearchResults pages;
    private EditText query;
    private TextView status, find;
    private LinearLayout list;
    private ScrollView scroll;
    private boolean ready, opened, keyboardVisible;
    private int indexed = -1;

    @Override public void onWindowFocusChanged(boolean focused) {
        super.onWindowFocusChanged(focused);
        if (focused && !opened && query != null) {
            opened = true;
            query.post(() -> {
                if (!alive() || !query.hasWindowFocus() || !query.isFocused()) return;
                InputMethodManager manager = getSystemService(InputMethodManager.class);
                if (BuildConfig.CAPTURE) manager.restartInput(query);
                boolean accepted = manager.showSoftInput(query, InputMethodManager.SHOW_IMPLICIT);
                if (BuildConfig.CAPTURE && accepted && manager.isActive(query))
                    Log.i(TAG, "NOTE_SEARCH_IME show=1 active=1");
            });
        }
    }

    private void reportReady() {
        if (BuildConfig.CAPTURE && indexed >= 0 && keyboardVisible) {
            Log.i(TAG, "NOTE_INDEXED versions=" + indexed);
            indexed = -1;
        }
    }
    private int pageCount;

    private int dp(int value) { return Math.round(value * getResources().getDisplayMetrics().density); }

    private GradientDrawable box(int color) {
        GradientDrawable result = new GradientDrawable();
        result.setColor(color);
        result.setCornerRadius(dp(13));
        return result;
    }

    private TextView text(LinearLayout parent, String title, int height, int size, int color) {
        TextView view = new TextView(this);
        view.setText(title);
        view.setGravity(Gravity.CENTER_VERTICAL);
        view.setTextSize(size);
        view.setTextColor(color);
        parent.addView(view, new LinearLayout.LayoutParams(MATCH_PARENT, dp(height)));
        return view;
    }

    private void layout() {
        LinearLayout page = new LinearLayout(this);
        page.setOrientation(LinearLayout.VERTICAL);
        page.setPadding(dp(22), dp(BuildConfig.SDK_DEVICE ? 33 : 17), dp(22), dp(BuildConfig.SDK_DEVICE ? 28 : 12));
        page.setBackgroundColor(0xfff5f1e8);
        boolean wide = getResources().getConfiguration().orientation ==
                android.content.res.Configuration.ORIENTATION_LANDSCAPE;
        LinearLayout controls = new LinearLayout(this);
        controls.setGravity(Gravity.CENTER_VERTICAL);
        if (wide) {
            TextView back = text(controls, getString(R.string.back_draft), 48, 16, GREEN);
            back.setLayoutParams(new LinearLayout.LayoutParams(dp(174), dp(48)));
            back.setOnClickListener(v -> finish());
        } else {
            text(page, getString(R.string.back_draft), 45, 16, GREEN).setOnClickListener(v -> finish());
            text(page, getString(R.string.search_title), 52, 30, INK).setTypeface(Typeface.DEFAULT_BOLD);
            text(page, getString(R.string.search_help), 34, 14, MUTED);
        }
        page.addView(controls, new LinearLayout.LayoutParams(MATCH_PARENT, dp(wide ? 54 : 74)));
        query = new EditText(this);
        query.setId(R.id.search_query);
        query.setSingleLine(true);
        query.setInputType(InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS);
        query.setHint(getString(R.string.search_hint));
        query.setTextSize(15);
        query.setTextColor(INK);
        query.setHintTextColor(MUTED);
        query.setBackground(box(0xfffffefa));
        query.setFilters(new InputFilter[]{new InputFilter.LengthFilter(96)});
        query.setPadding(dp(14), 0, dp(10), 0);
        query.setImeOptions(EditorInfo.IME_ACTION_SEARCH);
        int padding = page.getPaddingBottom();
        page.setOnApplyWindowInsetsListener((view, insets) -> {
            int type = WindowInsets.Type.ime();
            int bottom = insets.getInsets(type).bottom;
            view.setPadding(view.getPaddingLeft(), view.getPaddingTop(), view.getPaddingRight(),
                    wide ? Math.max(padding, bottom) : padding + bottom);
            if (wide && status != null) status.setVisibility(bottom > 0
                    ? android.view.View.GONE : android.view.View.VISIBLE);
            boolean visible = insets.isVisible(type);
            if (visible != keyboardVisible) {
                keyboardVisible = visible;
                if (BuildConfig.CAPTURE)
                    Log.i(TAG, "NOTE_SEARCH_INSETS visible=" + (visible ? 1 : 0) + " bottom=" + bottom);
                reportReady();
            }
            return insets;
        });
        controls.addView(query, new LinearLayout.LayoutParams(0, dp(50), 1));
        find = text(controls, getString(R.string.search_go), 50, 16, 0xffffffff);
        find.setGravity(Gravity.CENTER);
        find.setId(R.id.search_versions);
        find.setBackground(box(GREEN));
        LinearLayout.LayoutParams button = new LinearLayout.LayoutParams(dp(72), dp(50));
        button.leftMargin = dp(10);
        find.setLayoutParams(button);
        find.setOnClickListener(v -> search());
        query.setOnEditorActionListener((v, action, event) -> {
            if (event == null || event.getAction() == android.view.KeyEvent.ACTION_UP) search();
            return true;
        });
        status = text(page, getString(R.string.indexing), 38, 14, GREEN);
        scroll = new ScrollView(this);
        list = new LinearLayout(this);
        list.setOrientation(LinearLayout.VERTICAL);
        scroll.addView(list, new ScrollView.LayoutParams(MATCH_PARENT, WRAP_CONTENT));
        page.addView(scroll, new LinearLayout.LayoutParams(MATCH_PARENT, 0, 1));
        setContentView(page);
        query.requestFocus();
        enable(false);
    }

    private boolean alive() { return !isDestroyed() && !isFinishing(); }

    private void enable(boolean state) {
        ready = state;
        find.setEnabled(state);
        find.setAlpha(state ? 1f : 0.5f);
    }

    private void fail(String stage) {
        if (!alive()) return;
        if (pages != null) {
            pages.close();
            pages = null;
        }
        if (BuildConfig.CAPTURE) Log.e(TAG, "NOTE_SEARCH_FAILED stage=" + stage);
        status.setText(stage.equals("index") ? getString(R.string.no_index) : getString(R.string.search_error));
        enable(session != null && !stage.equals("index"));
    }

    @Override protected void onCreate(Bundle state) {
        super.onCreate(state);
        layout();
        if (BuildConfig.SDK_DEVICE) NoteActivity.systemBars(this);
        AppSearchManager manager = getSystemService(AppSearchManager.class);
        if (manager == null) {
            fail("index");
            return;
        }
        manager.createSearchSession(new AppSearchManager.SearchContext.Builder("history").build(), ui, result -> {
            if (!result.isSuccess()) {
                fail("index");
                return;
            }
            session = result.getResultValue();
            if (!alive()) {
                session.close();
                return;
            }
            AppSearchSchema schema = new AppSearchSchema.Builder(TYPE)
                    .addProperty(new AppSearchSchema.StringPropertyConfig.Builder(BODY)
                            .setCardinality(AppSearchSchema.PropertyConfig.CARDINALITY_REQUIRED)
                            .setIndexingType(AppSearchSchema.StringPropertyConfig.INDEXING_TYPE_PREFIXES)
                            .setTokenizerType(AppSearchSchema.StringPropertyConfig.TOKENIZER_TYPE_PLAIN).build())
                    .addProperty(new AppSearchSchema.LongPropertyConfig.Builder("number").build()).build();
            session.setSchema(new SetSchemaRequest.Builder().addSchemas(schema).build(), worker, ui, changed -> {
                if (!alive()) return;
                if (!changed.isSuccess()) { fail("index"); return; }
                session.remove("", new SearchSpec.Builder().addFilterNamespaces(SPACE).build(), ui, cleared -> {
                    if (!alive()) return;
                    if (cleared.isSuccess()) worker.execute(this::index); else fail("index");
                });
            });
        });
    }

    private void index() {
        try (NoteStore store = new NoteStore(getApplicationContext())) {
            List<NoteStore.Revision> versions = store.history();
            PutDocumentsRequest.Builder request = new PutDocumentsRequest.Builder();
            for (NoteStore.Revision row : versions)
                request.addGenericDocuments(new GenericDocument.Builder<>(SPACE, Long.toString(row.id), TYPE)
                        .setScore(row.number).setPropertyLong("number", row.number)
                        .setPropertyString(BODY, row.text).build());
            runOnUiThread(() -> {
                if (!alive()) return;
                session.put(request.build(), ui, new BatchResultCallback<String, Void>() {
                    @Override public void onResult(AppSearchBatchResult<String, Void> result) {
                        if (!alive()) return;
                        if (!result.isSuccess() || result.getSuccesses().size() != versions.size()) {
                            fail("index");
                            return;
                        }
                        status.setText(getString(R.string.indexed, versions.size()));
                        enable(true);
                        indexed = versions.size();
                        reportReady();
                    }
                    @Override public void onSystemError(Throwable error) { fail("index"); }
                });
            });
        } catch (RuntimeException error) {
            runOnUiThread(() -> fail("index"));
        }
    }

    private void search() {
        if (!ready) return;
        String terms = query.getText().toString().trim().replaceAll("[^\\p{L}\\p{N}_]+", " ").trim();
        if (BuildConfig.CAPTURE && !"bnd".equals(terms)) {
            fail("query");
            return;
        }
        if (terms.isEmpty() && !query.getText().toString().trim().isEmpty()) {
            status.setText(getString(R.string.letters_digits));
            return;
        }
        InputMethodManager manager = getSystemService(InputMethodManager.class);
        boolean hidden = manager.hideSoftInputFromWindow(query.getWindowToken(), 0);
        if (BuildConfig.CAPTURE && hidden && manager.isActive(query))
            Log.i(TAG, "NOTE_SEARCH_IME hide=1 active=1");
        enable(false);
        list.removeAllViews();
        matches.clear();
        pageCount = 0;
        status.setText(getString(R.string.searching));
        SearchSpec spec = new SearchSpec.Builder().addFilterNamespaces(SPACE).addFilterSchemas(TYPE)
                .setTermMatch(SearchSpec.TERM_MATCH_PREFIX)
                .setRankingStrategy(SearchSpec.RANKING_STRATEGY_DOCUMENT_SCORE)
                .setOrder(SearchSpec.ORDER_DESCENDING).setResultCountPerPage(1).build();
        pages = session.search(terms, spec);
        nextPage();
    }

    private void nextPage() {
        pages.getNextPage(ui, page -> {
            if (!alive()) return;
            if (!page.isSuccess()) { fail("query"); return; }
            List<SearchResult> hits = page.getResultValue();
            if (!hits.isEmpty()) {
                if (++pageCount > NoteStore.LIMIT || matches.size() + hits.size() > NoteStore.LIMIT) {
                    fail("limit");
                    return;
                }
                for (SearchResult hit : hits) matches.add(hit.getGenericDocument());
                query.post(() -> { if (alive()) nextPage(); });
                return;
            }
            pages.close();
            pages = null;
            for (GenericDocument hit : matches) render(hit);
            scroll.scrollTo(0, 0);
            status.setText(matches.isEmpty() ? getString(R.string.no_matches) : getString(R.string.matches, matches.size()));
            enable(true);
            if (BuildConfig.CAPTURE)
                Log.i(TAG, "NOTE_RESULTS matches=" + matches.size() + " pages=" + pageCount);
        });
    }

    private void render(GenericDocument hit) {
        long number = hit.getPropertyLong("number");
        LinearLayout row = new LinearLayout(this);
        row.setOrientation(LinearLayout.VERTICAL);
        row.setPadding(dp(16), dp(11), dp(16), dp(12));
        row.setBackground(box(0xfffffefa));
        LinearLayout.LayoutParams params = new LinearLayout.LayoutParams(MATCH_PARENT, dp(111));
        params.bottomMargin = dp(10);
        list.addView(row, params);
        text(row, getString(R.string.result_number, number), 29, 14, GREEN).setTypeface(Typeface.DEFAULT_BOLD);
        String body = hit.getPropertyString(BODY);
        TextView preview = text(row, TextUtils.isEmpty(body) ? getString(R.string.blank) : body, 56, 17, INK);
        preview.setMaxLines(2);
        preview.setEllipsize(TextUtils.TruncateAt.END);
        row.setOnClickListener(v -> choose(hit));
    }

    private void choose(GenericDocument hit) {
        if (!ready) return;
        enable(false);
        session.getByDocumentId(new GetByDocumentIdRequest.Builder(SPACE).addIds(hit.getId()).build(),
                ui, new BatchResultCallback<String, GenericDocument>() {
            @Override public void onResult(AppSearchBatchResult<String, GenericDocument> result) {
                if (!alive()) return;
                GenericDocument found = result.getSuccesses().get(hit.getId());
                if (found == null || !hit.getPropertyString(BODY).equals(found.getPropertyString(BODY))) {
                    fail("read");
                    return;
                }
                long id = Long.parseLong(found.getId());
                if (BuildConfig.CAPTURE) Log.i(TAG, "NOTE_PICKED version=" + found.getPropertyLong("number"));
                setResult(RESULT_OK, new Intent().putExtra("revision", id));
                finish();
            }
            @Override public void onSystemError(Throwable error) { fail("read"); }
        });
    }

    @Override protected void onDestroy() {
        worker.shutdown();
        if (pages != null) pages.close();
        if (session != null) session.close();
        super.onDestroy();
    }
}
