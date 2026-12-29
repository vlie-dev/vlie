//! verdict: javac 27.0.1.1 reject h=33974f21b06148fe compiler.err.attribute.value.must.be.constant@7:18 compiler.err.attribute.value.must.be.constant@10:16
@interface Count { int value(); }
@interface Label { String value(); }
class Holder {
    static final int FIXED = 1;
    static int mutable = 2;
    @Count(FIXED + mutable)
    //~^ J15028 non-constant-operand
    void sum() {}
    @Label("n" + mutable)
    //~^ J15028 non-constant-operand
    void text() {}
}
