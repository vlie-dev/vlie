//! tests: J15028 constant-variable
//! expect: none
//! verdict: javac 27.0.1.1 accept h=4ca38365d90031a3
@interface Count { int value(); }
@interface Label { String value(); }
interface Limits { int MAX = 9; }
class Holder implements Limits {
    static final int FIXED = 1;
    static final String NAME = "n";
    @Count(FIXED) void own() {}
    @Count(Holder.FIXED) void qualified() {}
    @Count(Integer.MAX_VALUE) void library() {}
    @Count(MAX) void inherited() {}
    @Count((FIXED + 2) * -FIXED) void folded() {}
    @Count((int) 2.5) void cast() {}
    @Label(NAME + FIXED) void concatenated() {}
}
