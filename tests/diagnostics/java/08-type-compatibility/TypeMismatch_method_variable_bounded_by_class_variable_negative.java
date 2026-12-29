//! tests: J08001 method-variable-bounded-by-class-variable
//! expect: none
//! verdict: javac 27.0.1.1 accept h=d505629c96bf80d1
// A method's `<T extends B>` bounded by its class's own type variable `B` is a
// subtype of `B`, so `self()` returned from another `<T extends B> T` method
// solves its variable to that method's `T`, the glb of `T` and `B` (spring's
// `AbstractMockMvcBuilder.addFilters`).
abstract class SelfReturning<B extends SelfReturning<B>> {
    public final <T extends B> T addFilters(String... filters) {
        return self();
    }

    public final <T extends B> T alwaysDo(Runnable handler) {
        T result = self();
        return result;
    }

    @SuppressWarnings("unchecked")
    protected <T extends B> T self() {
        return (T) this;
    }
}
