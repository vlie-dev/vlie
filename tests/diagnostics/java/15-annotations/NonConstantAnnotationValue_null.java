//! verdict: javac 27.0.1.1 reject h=08f28f54ff769ec4 compiler.err.attribute.value.must.be.constant@4:12
@interface Label { String value(); }
class Holder {
    @Label(null)
    //~^ J15028 null-for-string
    void none() {}
}
