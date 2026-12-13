package org.bndroid.preview;

import android.app.appsearch.AppSearchBatchResult;
import android.app.appsearch.AppSearchResult;
import android.app.appsearch.AppSearchSchema;
import android.app.appsearch.GenericDocument;
import android.app.appsearch.GetByDocumentIdRequest;
import android.app.appsearch.RemoveByDocumentIdRequest;
import android.app.appsearch.ReportUsageRequest;
import android.app.appsearch.SearchResult;
import android.app.appsearch.SearchSpec;
import android.app.appsearch.SetSchemaResponse;
import android.os.Binder;
import android.os.IBinder;
import android.os.IInterface;
import android.os.Parcel;
import android.os.Parcelable;
import android.os.Process;
import android.util.Log;

import java.lang.reflect.Field;
import java.lang.reflect.InvocationHandler;
import java.lang.reflect.Method;
import java.lang.reflect.Proxy;
import java.util.ArrayList;
import java.util.Comparator;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Objects;

import static android.app.appsearch.AppSearchResult.*;
import org.bndroid.preview.SearchIndex.Failure;

/** A process-local Android 16 AIDL endpoint. Framework classes own sessions,
 * SearchResults, callback executors and all request/result parcelables. */
final class LocalSearch implements InvocationHandler {
    private static final String API = "android.app.appsearch.";
    private static final String AIDL = API + "aidl.";
    private static final String SERVICE = AIDL + "IAppSearchManager";
    private static final String RESULT = AIDL + "AppSearchResultParcel";
    private static final String BATCH = AIDL + "AppSearchBatchResultParcel";
    private static final String TAG = "bndroid-preview";
    private static final int MAX_DATABASES = 8, MAX_PAGES = 8;
    private final Binder binder = new Binder();
    private final String owner;
    private final Map<String, SearchIndex> stores = new LinkedHashMap<>();
    private final Map<Long, Page> pages = new LinkedHashMap<>();
    private long token;

    private LocalSearch(String owner) { this.owner = owner; }

    @SuppressWarnings("unchecked")
    static void install(String owner) {
        try {
            Field field = Class.forName("android.os.ServiceManager").getDeclaredField("sCache");
            field.setAccessible(true);
            Map<String, IBinder> cache = (Map<String, IBinder>)field.get(null);
            Class<?> type = Class.forName(SERVICE);
            LocalSearch service = new LocalSearch(owner);
            IInterface local = (IInterface)Proxy.newProxyInstance(type.getClassLoader(), new Class<?>[]{type}, service);
            service.binder.attachInterface(local, SERVICE);
            // Before Application.onCreate. No publication outside this worker.
            synchronized (cache) {
                if (!cache.containsKey("app_search")) cache.put("app_search", service.binder);
            }
        } catch (ReflectiveOperationException | RuntimeException error) {
            Log.w(TAG, "PREVIEW_APPSEARCH_UNAVAILABLE", error);
        }
    }

    private static Object read(Object from, String method) throws ReflectiveOperationException {
        return from.getClass().getMethod(method).invoke(from);
    }

    private static Object wrap(String type, String method, Class<?> valueType, Object value)
            throws ReflectiveOperationException {
        return Class.forName(type).getMethod(method, valueType).invoke(null, value);
    }

    private static Object ok() throws ReflectiveOperationException {
        return Class.forName(RESULT).getMethod("fromVoid").invoke(null);
    }

    private static Object failure(int code, String message) throws ReflectiveOperationException {
        return wrap(RESULT, "fromFailedResult", AppSearchResult.class, AppSearchResult.newFailedResult(code, message));
    }

    @Override public Object invoke(Object proxy, Method method, Object[] args) throws Throwable {
        String name = method.getName();
        switch (name) {
            case "asBinder": return binder;
            case "hashCode": return System.identityHashCode(proxy);
            case "equals": return proxy == args[0];
            case "toString": return SERVICE;
        }
        boolean batch = args.length == 2 && method.getParameterTypes()[1].getName()
                .equals(AIDL + "IAppSearchBatchResultCallback");
        Object result;
        boolean error = false;
        try {
            synchronized (this) {
                result = perform(name, args[0]);
            }
        } catch (Failure rejected) {
            error = true;
            result = failure(rejected.code, rejected.getMessage());
        } catch (ReflectiveOperationException | RuntimeException exception) {
            Throwable reason = exception.getCause() == null ? exception : exception.getCause();
            Log.w(TAG, "PREVIEW_APPSEARCH_ERROR operation=" + name + " type=" + reason.getClass().getName());
            error = true;
            result = failure(RESULT_INTERNAL_ERROR, "AppSearch operation failed");
        }
        Log.i(TAG, "PREVIEW_APPSEARCH operation=" + name + " accepted=" + (error ? 0 : 1));
        if (method.getReturnType() != void.class) return result;
        if (args.length == 2) {
            // Never invoke a callback under the index lock. A direct executor
            // can immediately open another session or request the next page.
            Class<?> type = method.getParameterTypes()[1];
            type.getMethod(batch && error ? "onSystemError" : "onResult",
                    Class.forName(batch && !error ? BATCH : RESULT)).invoke(args[1], result);
        }
        return null;
    }

    private void authorize(String name, Object request) throws ReflectiveOperationException {
        Object caller = read(request, "getCallerAttributionSource");
        if (!owner.equals(read(caller, "getPackageName")) || (int)read(caller, "getUid") != Process.myUid()
                || !Process.myUserHandle().equals(read(request, "getUserHandle")))
            throw new Failure(RESULT_SECURITY_ERROR, "Different caller");
        if (name.equals("getSchema") || name.equals("getDocuments") || name.equals("reportUsage")) {
            if (!owner.equals(read(request, "getTargetPackageName")))
                throw new Failure(RESULT_SECURITY_ERROR, "Nonlocal package");
        }
        if (name.equals("getSchema") || name.equals("getDocuments") || name.equals("globalSearch")
                || name.equals("getNextPage") || name.equals("invalidateNextPageToken")) {
            if ((boolean)read(request, "isForEnterprise"))
                throw new Failure(RESULT_SECURITY_ERROR, "Work profile unavailable");
        }
    }

    @SuppressWarnings("unchecked")
    private Object perform(String name, Object request) throws ReflectiveOperationException {
        authorize(name, request);
        for (SearchIndex index : stores.values()) index.expire();
        switch (name) {
            case "initialize": return ok();
            case "persistToDisk": return null; // Session storage is discarded on process exit.
            case "invalidateNextPageToken":
                pages.remove((long)read(request, "getNextPageToken"));
                return null;
            case "getNextPage": {
                long id = (long)read(request, "getNextPageToken");
                if (id == 0) return page(new Page(null, 1));
                Page page = pages.get(id);
                if (page == null || !Objects.equals(page.database, read(request, "getDatabaseName")))
                    throw new Failure(RESULT_INVALID_ARGUMENT, "Stale page");
                pages.remove(id);
                return page(page);
            }
            case "globalSearch": return search(null, request);
            case "getSchema": case "setSchema": case "getNamespaces": case "putDocuments":
            case "getDocuments": case "removeByDocumentId": case "removeByQuery": case "search":
            case "getStorageInfo": case "reportUsage": break;
            default: throw new Failure(RESULT_INVALID_ARGUMENT, "Unsupported local AppSearch operation");
        }
        String database = (String)read(request, "getDatabaseName");
        if (database == null || database.length() > 128 || database.contains("/"))
            throw new Failure(RESULT_INVALID_ARGUMENT, "Invalid database name");
        SearchIndex index = stores.get(database);
        if (index == null) {
            if (stores.size() >= MAX_DATABASES) throw new Failure(RESULT_OUT_OF_SPACE, "Too many databases");
            index = new SearchIndex();
            stores.put(database, index);
        }
        switch (name) {
            case "getSchema":
                return wrap(RESULT, "fromGetSchemaResponse", android.app.appsearch.GetSchemaResponse.class, index.schema());
            case "setSchema": {
                boolean force = (boolean)read(request, "isForceOverride");
                SetSchemaResponse response = index.setSchema((List<AppSearchSchema>)read(request, "getSchemas"),
                        (int)read(request, "getSchemaVersion"), force);
                Class<?> type = Class.forName(API + "InternalSetSchemaResponse");
                boolean refused = !force && (!response.getIncompatibleTypes().isEmpty() || !response.getDeletedTypes().isEmpty());
                Object internal = refused
                        ? type.getMethod("newFailedSetSchemaResponse", SetSchemaResponse.class, String.class)
                                .invoke(null, response, "Incompatible local schema")
                        : wrap(type.getName(), "newSuccessfulSetSchemaResponse", SetSchemaResponse.class, response);
                return wrap(RESULT, "fromInternalSetSchemaResponse", type, internal);
            }
            case "getNamespaces": return wrap(RESULT, "fromStringList", List.class, index.namespaces());
            case "getStorageInfo":
                return wrap(RESULT, "fromStorageInfo", android.app.appsearch.StorageInfo.class, index.storage());
            case "search": return search(database, request);
            case "removeByQuery":
                index.search(owner, database, (String)read(request, "getQueryExpression"),
                        (SearchSpec)read(request, "getSearchSpec"), null, true);
                return ok();
            case "reportUsage":
                if ((boolean)read(request, "isSystemUsage")) throw new Failure(RESULT_SECURITY_ERROR, "System usage");
                index.report((ReportUsageRequest)read(request, "getReportUsageRequest"));
                return ok();
            default: return batch(index, name, request);
        }
    }

    // A local Binder invocation does not automatically copy mutable arrays.
    // Give the index and the app separate copies in both directions.
    private static Parcelable snapshot(Parcelable value) throws ReflectiveOperationException {
        Parcel parcel = Parcel.obtain();
        try {
            value.writeToParcel(parcel, 0);
            if (parcel.dataSize() > 65536 || parcel.hasFileDescriptors())
                throw new Failure(RESULT_OUT_OF_SPACE, "Unsupported document size");
            parcel.setDataPosition(0);
            Parcelable.Creator<?> creator = (Parcelable.Creator<?>)value.getClass().getField("CREATOR").get(null);
            return (Parcelable)creator.createFromParcel(parcel);
        } finally {
            parcel.recycle();
        }
    }

    private static GenericDocument document(Parcelable value) throws ReflectiveOperationException {
        return GenericDocument.class.getConstructor(value.getClass()).newInstance(value);
    }

    private Object batch(SearchIndex index, String name, Object request) throws ReflectiveOperationException {
        AppSearchBatchResult.Builder<String, Object> result = new AppSearchBatchResult.Builder<>();
        boolean lookup = name.equals("getDocuments");
        if (name.equals("putDocuments")) {
            Object docs = read(request, "getDocumentsParcel");
            List<?> entries = (List<?>)read(docs, "getDocumentParcels");
            if (entries.size() > SearchIndex.LIMIT || !((List<?>)read(docs, "getTakenActionGenericDocumentParcels")).isEmpty())
                throw new Failure(RESULT_INVALID_ARGUMENT, "Unsupported document batch");
            for (Object raw : entries) {
                String id = (String)read(raw, "getId");
                try {
                    Parcelable copy = snapshot((Parcelable)raw);
                    index.put(document(copy), copy);
                    result.setSuccess(id, null);
                } catch (Failure bad) {
                    result.setFailure(id, bad.code, bad.getMessage());
                }
            }
        } else {
            GetByDocumentIdRequest get = lookup ? (GetByDocumentIdRequest)read(request, "getGetByDocumentIdRequest") : null;
            RemoveByDocumentIdRequest remove = lookup ? null :
                    (RemoveByDocumentIdRequest)read(request, "getRemoveByDocumentIdRequest");
            java.util.Set<String> ids = lookup ? get.getIds() : remove.getIds();
            if (ids.size() > SearchIndex.LIMIT) throw new Failure(RESULT_INVALID_ARGUMENT, "Too many document IDs");
            for (String id : ids) {
                try {
                    if (lookup) {
                        GenericDocument doc = index.get(get.getNamespace(), id, get.getProjections());
                        result.setSuccess(id, snapshot((Parcelable)read(doc, "getDocumentParcel")));
                    } else {
                        index.remove(remove.getNamespace(), id);
                        result.setSuccess(id, null);
                    }
                } catch (Failure bad) {
                    result.setFailure(id, bad.code, bad.getMessage());
                }
            }
        }
        return wrap(BATCH, lookup ? "fromStringToGenericDocumentParcel" : "fromStringToVoid",
                AppSearchBatchResult.class, result.build());
    }

    private static final class Page {
        final String database;
        final int limit;
        final List<SearchResult> hits = new ArrayList<>();
        int offset;
        Page(String database, int limit) {
            this.database = database;
            this.limit = limit;
        }
    }

    private Object search(String database, Object request) throws ReflectiveOperationException {
        SearchSpec spec = (SearchSpec)read(request, "getSearchSpec");
        String query = (String)read(request, "getSearchExpression");
        Page page = new Page(database, spec.getResultCountPerPage());
        for (Map.Entry<String, SearchIndex> entry : stores.entrySet())
            if (database == null || database.equals(entry.getKey()))
                entry.getValue().search(owner, entry.getKey(), query, spec, page.hits, false);
        Comparator<SearchResult> order = Comparator.comparingDouble(SearchResult::getRankingSignal);
        page.hits.sort(spec.getOrder() == SearchSpec.ORDER_ASCENDING ? order : order.reversed());
        return page(page);
    }

    private Object page(Page page) throws ReflectiveOperationException {
        int end = Math.min(page.hits.size(), page.offset + page.limit);
        List<SearchResult> rows = new ArrayList<>();
        for (; page.offset < end; ++page.offset) rows.add((SearchResult)snapshot(page.hits.get(page.offset)));
        long next = 0;
        if (page.offset < page.hits.size()) {
            if (pages.size() >= MAX_PAGES) pages.remove(pages.keySet().iterator().next());
            next = ++token;
            pages.put(next, page);
        }
        Class<?> type = Class.forName(API + "SearchResultPage");
        Object data = type.getConstructor(long.class, List.class).newInstance(next, rows);
        return wrap(RESULT, "fromSearchResultPage", type, data);
    }
}
