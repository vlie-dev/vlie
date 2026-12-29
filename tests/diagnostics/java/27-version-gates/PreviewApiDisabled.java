//! tests: J27019 preview-api-type-without-preview
//! verdict: javac 27.0.1.1 reject h=e7b913b46f2cc42c compiler.err.is.preview@5:25 compiler.err.is.preview@9:34
class Tasks {
    @SuppressWarnings("rawtypes")
    java.util.concurrent.StructuredTaskScope scope;
    //~^ J27019 preview-api-type-without-preview

    @SuppressWarnings("rawtypes")
    void run(java.util.concurrent.StructuredTaskScope other) {}
    //~^ J27019 preview-api-type-without-preview
}
