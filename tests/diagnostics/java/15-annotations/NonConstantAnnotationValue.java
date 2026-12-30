//! verdict: javac 27.0.1.1 reject h=3cb537e868902c6c compiler.err.attribute.value.must.be.constant@5:12
@interface Count { int value(); }
class Holder {
    static int mutable = 2;
    @Count(mutable)
    //~^ J15028 non-final-field
    void read() {}
}
