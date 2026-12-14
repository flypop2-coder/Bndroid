package org.bndroid.preview;

import android.app.appsearch.AppSearchSchema;
import android.app.appsearch.AppSearchSchema.PropertyConfig;
import android.app.appsearch.AppSearchSchema.StringPropertyConfig;
import android.app.appsearch.GenericDocument;
import android.app.appsearch.GetSchemaResponse;
import android.app.appsearch.ReportUsageRequest;
import android.app.appsearch.SearchResult;
import android.app.appsearch.SearchSpec;
import android.app.appsearch.SetSchemaResponse;
import android.app.appsearch.StorageInfo;
import android.os.Parcel;
import android.os.Parcelable;

import java.lang.reflect.Array;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.LinkedHashMap;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.Set;

import static android.app.appsearch.AppSearchResult.*;

/** One user, package and database. LocalSearch serializes all mutations and page snapshots. */
final class SearchIndex {
    static final int LIMIT = 256;
    static final class Failure extends RuntimeException {
        final int code;
        Failure(int code, String message) {
            super(message);
            this.code = code;
        }
    }

    private static final class Row {
        final GenericDocument doc;
        final int size;
        long uses, last;
        Row(GenericDocument doc, int size) {
            this.doc = doc;
            this.size = size;
        }
    }

    private Map<String, AppSearchSchema> schemas = new LinkedHashMap<>();
    private final Map<String, Row> rows = new LinkedHashMap<>();
    private int version;

    private static String key(String namespace, String id) {
        return namespace.length() + ":" + namespace + id;
    }

    void expire() {
        long now = System.currentTimeMillis();
        rows.values().removeIf(row -> row.doc.getTtlMillis() > 0
                && now - row.doc.getCreationTimestampMillis() >= row.doc.getTtlMillis());
    }

    GetSchemaResponse schema() {
        GetSchemaResponse.Builder result = new GetSchemaResponse.Builder().setVersion(version);
        for (AppSearchSchema type : schemas.values()) result.addSchema(type);
        return result.build();
    }

    SetSchemaResponse setSchema(List<AppSearchSchema> requested, int newVersion, boolean force) {
        if (requested.size() > 64) throw new Failure(RESULT_OUT_OF_SPACE, "Too many schema types");
        Map<String, AppSearchSchema> next = new LinkedHashMap<>();
        if (newVersion < 0) throw new Failure(RESULT_INVALID_SCHEMA, "Invalid schema version");
        int bytes = 0;
        for (AppSearchSchema type : requested) {
            if (type.getProperties().size() > 64 || next.put(type.getSchemaType(), type) != null)
                throw new Failure(RESULT_INVALID_SCHEMA, "Invalid schema definition");
            bytes += size(type);
            if (bytes > 128 * 1024) throw new Failure(RESULT_OUT_OF_SPACE, "Schema too large");
        }
        SetSchemaResponse.Builder response = new SetSchemaResponse.Builder();
        Set<String> changed = new LinkedHashSet<>();
        for (AppSearchSchema old : schemas.values()) {
            String name = old.getSchemaType();
            AppSearchSchema replacement = next.get(name);
            if (replacement == null) {
                response.addDeletedType(name);
                changed.add(name);
            } else if (!compatible(old, replacement)) {
                response.addIncompatibleType(name);
                changed.add(name);
            }
        }
        if (force || changed.isEmpty()) {
            rows.values().removeIf(row -> changed.contains(row.doc.getSchemaType()));
            schemas = next;
            version = next.isEmpty() ? 0 : newVersion;
        }
        return response.build();
    }

    private static boolean compatible(AppSearchSchema old, AppSearchSchema next) {
        Map<String, PropertyConfig> prior = new HashMap<>();
        for (PropertyConfig p : old.getProperties()) prior.put(p.getName(), p);
        for (PropertyConfig p : next.getProperties()) {
            PropertyConfig before = prior.remove(p.getName());
            if (before == null) {
                if (p.getCardinality() == PropertyConfig.CARDINALITY_REQUIRED) return false;
            } else if (before.getClass() != p.getClass() || before.getCardinality() < p.getCardinality()) {
                return false;
            }
        }
        return prior.isEmpty();
    }

    private static int size(Parcelable value) {
        Parcel parcel = Parcel.obtain();
        try {
            value.writeToParcel(parcel, 0);
            return parcel.dataSize();
        } finally {
            parcel.recycle();
        }
    }

    private void validate(GenericDocument doc, int depth) {
        AppSearchSchema schema = schemas.get(doc.getSchemaType());
        if (schema == null || depth > 4) throw new Failure(RESULT_INVALID_SCHEMA, "Unknown or deep document type");
        int found = 0;
        for (PropertyConfig field : schema.getProperties()) {
            Object value = doc.getProperty(field.getName());
            int count = value == null ? 0 : Array.getLength(value);
            if (count == 0 && field.getCardinality() == PropertyConfig.CARDINALITY_REQUIRED
                    || count > 1 && field.getCardinality() != PropertyConfig.CARDINALITY_REPEATED)
                throw new Failure(RESULT_INVALID_ARGUMENT, "Invalid property cardinality");
            if (value == null) continue;
            ++found;
            if (field instanceof AppSearchSchema.DocumentPropertyConfig && value instanceof GenericDocument[]) {
                String type = ((AppSearchSchema.DocumentPropertyConfig)field).getSchemaType();
                for (GenericDocument nested : (GenericDocument[])value) {
                    if (!type.equals(nested.getSchemaType()))
                        throw new Failure(RESULT_INVALID_ARGUMENT, "Invalid nested type");
                    validate(nested, depth + 1);
                }
            } else if (!(field instanceof StringPropertyConfig && value instanceof String[]
                    || field instanceof AppSearchSchema.LongPropertyConfig && value instanceof long[]
                    || field instanceof AppSearchSchema.DoublePropertyConfig && value instanceof double[]
                    || field instanceof AppSearchSchema.BooleanPropertyConfig && value instanceof boolean[]
                    || field instanceof AppSearchSchema.BytesPropertyConfig && value instanceof byte[][])) {
                throw new Failure(RESULT_INVALID_ARGUMENT, "Unsupported or mismatched property type");
            }
        }
        if (found != doc.getPropertyNames().size()) throw new Failure(RESULT_INVALID_ARGUMENT, "Unknown property");
    }

    void put(GenericDocument doc, Parcelable data) {
        int bytes = size(data);
        if (bytes > 64 * 1024) throw new Failure(RESULT_OUT_OF_SPACE, "Document too large");
        validate(doc, 0);
        String key = key(doc.getNamespace(), doc.getId());
        int total = bytes;
        for (Map.Entry<String, Row> item : rows.entrySet())
            if (!key.equals(item.getKey())) total += item.getValue().size;
        if (total > 512 * 1024 || rows.size() >= LIMIT && !rows.containsKey(key))
            throw new Failure(RESULT_OUT_OF_SPACE, "Temporary index full");
        rows.put(key, new Row(doc, bytes));
    }

    private Row require(String namespace, String id) {
        Row row = rows.get(key(namespace, id));
        if (row == null) throw new Failure(RESULT_NOT_FOUND, "No matching document");
        return row;
    }

    GenericDocument get(String namespace, String id, Map<String, List<String>> projection) {
        return project(require(namespace, id).doc, projection);
    }

    void remove(String namespace, String id) {
        if (rows.remove(key(namespace, id)) == null) throw new Failure(RESULT_NOT_FOUND, "No matching document");
    }

    void report(ReportUsageRequest request) {
        Row row = require(request.getNamespace(), request.getDocumentId());
        ++row.uses;
        row.last = Math.max(row.last, request.getUsageTimestampMillis());
    }

    List<String> namespaces() {
        Set<String> names = new LinkedHashSet<>();
        for (Row row : rows.values()) names.add(row.doc.getNamespace());
        return new ArrayList<>(names);
    }

    StorageInfo storage() {
        long size = 0;
        for (Row row : rows.values()) size += row.size;
        return new StorageInfo.Builder().setSizeBytes(size).setAliveDocumentsCount(rows.size())
                .setAliveNamespacesCount(namespaces().size()).build();
    }

    private static GenericDocument project(GenericDocument doc, Map<String, List<String>> projections) {
        List<String> fields = projections.getOrDefault(doc.getSchemaType(), projections.get("*"));
        if (fields == null) return doc;
        GenericDocument.Builder<?> copy = new GenericDocument.Builder<>(doc);
        for (String name : doc.getPropertyNames()) if (!fields.contains(name)) copy.clearProperty(name);
        return copy.build();
    }

    private static boolean included(List<String> allowed, String value) {
        return allowed.isEmpty() || allowed.contains(value);
    }

    private boolean matches(GenericDocument doc, String term, SearchSpec spec) {
        String[] parts = term.split(":", 2);
        String token = parts[parts.length - 1].toLowerCase(Locale.ROOT);
        Map<String, List<String>> filters = spec.getFilterProperties();
        List<String> include = filters.getOrDefault(doc.getSchemaType(), filters.get("*"));
        for (PropertyConfig field : schemas.get(doc.getSchemaType()).getProperties()) {
            if (!(field instanceof StringPropertyConfig) || parts.length == 2 && !parts[0].equals(field.getName())
                    || include != null && !include.contains(field.getName())) continue;
            StringPropertyConfig config = (StringPropertyConfig)field;
            if (config.getIndexingType() == StringPropertyConfig.INDEXING_TYPE_NONE) continue;
            String[] strings = doc.getPropertyStringArray(config.getName());
            if (strings == null) continue;
            boolean prefix = spec.getTermMatch() == SearchSpec.TERM_MATCH_PREFIX
                    && config.getIndexingType() == StringPropertyConfig.INDEXING_TYPE_PREFIXES;
            for (String text : strings) {
                String lower = text.toLowerCase(Locale.ROOT);
                String[] words = config.getTokenizerType() == StringPropertyConfig.TOKENIZER_TYPE_VERBATIM
                        ? new String[]{lower} : lower.split("[^\\p{L}\\p{N}_]+");
                for (String word : words) if (prefix ? word.startsWith(token) : word.equals(token)) return true;
            }
        }
        return false;
    }

    private static double rank(Row row, SearchSpec spec) {
        switch (spec.getRankingStrategy()) {
            case SearchSpec.RANKING_STRATEGY_NONE: return 0;
            case SearchSpec.RANKING_STRATEGY_DOCUMENT_SCORE: return row.doc.getScore();
            case SearchSpec.RANKING_STRATEGY_CREATION_TIMESTAMP: return row.doc.getCreationTimestampMillis();
            case SearchSpec.RANKING_STRATEGY_USAGE_COUNT: return row.uses;
            case SearchSpec.RANKING_STRATEGY_USAGE_LAST_USED_TIMESTAMP: return row.last;
            default: throw new Failure(RESULT_INVALID_ARGUMENT, "Unsupported ranking strategy");
        }
    }

    void search(String owner, String database, String query, SearchSpec spec,
                List<SearchResult> hits, boolean delete) {
        if (query.length() > 512 || spec.getJoinSpec() != null || spec.getResultGroupingTypeFlags() != 0
                || !query.matches("[\\p{L}\\p{N}_:\\s]*"))
            throw new Failure(RESULT_INVALID_ARGUMENT, "Unsupported query expression");
        if (!included(spec.getFilterPackageNames(), owner)) return;
        String[] terms = query.trim().isEmpty() ? new String[0] : query.trim().split("\\s+");
        for (String term : terms)
            if (term.equals("OR") || term.startsWith(":") || term.endsWith(":")
                    || term.indexOf(':') != term.lastIndexOf(':'))
                throw new Failure(RESULT_INVALID_ARGUMENT, "Unsupported query term");
        List<String> remove = new ArrayList<>();
        outer: for (Map.Entry<String, Row> item : rows.entrySet()) {
            Row row = item.getValue();
            GenericDocument doc = row.doc;
            if (!included(spec.getFilterSchemas(), doc.getSchemaType())
                    || !included(spec.getFilterNamespaces(), doc.getNamespace())
                    || !included(spec.getFilterDocumentIds(), doc.getId())) continue;
            for (String term : terms) if (!matches(doc, term, spec)) continue outer;
            if (delete) {
                remove.add(item.getKey());
            } else {
                hits.add(new SearchResult.Builder(owner, database).setRankingSignal(rank(row, spec))
                        .setGenericDocument(project(doc, spec.getProjections())).build());
            }
        }
        for (String key : remove) rows.remove(key);
    }
}
