//! tests: J30002 long-literal-product-selects-long-overload
//! expect: none
//! xlint: deprecation
//! verdict: javac 27.0.1.1 accept h=26f8fe7cf88dd91f
// elasticsearch's parquet `withRowGroupSize(64L * 1024 * 1024)`: a product
// of a `long` literal and `int` literals is a `long` (JLS 5.6), so the call
// selects `withRowGroupSize(long)`, not the deprecated `(int)` overload.
abstract class Builder<T, SELF extends Builder<T, SELF>> {
    protected abstract SELF self();

    @Deprecated
    public SELF withRowGroupSize(int size) {
        return withRowGroupSize((long) size);
    }

    public SELF withRowGroupSize(long size) {
        return self();
    }

    @Deprecated
    public SELF withScale(float scale) {
        return self();
    }

    public SELF withScale(double scale) {
        return self();
    }

    public SELF withType(String s) {
        return self();
    }
}

class GroupBuilder extends Builder<String, GroupBuilder> {
    protected GroupBuilder self() {
        return this;
    }

    static GroupBuilder builder() {
        return new GroupBuilder();
    }
}

class Use {
    void m() {
        GroupBuilder.builder().withType("x").withRowGroupSize(64L * 1024 * 1024);
        GroupBuilder.builder().withRowGroupSize(1024 * 64L);
        GroupBuilder.builder().withScale(2f * 1.5);
        GroupBuilder.builder().withScale(1.5 + 2f);
    }
}
