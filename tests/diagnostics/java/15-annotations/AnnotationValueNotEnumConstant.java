//! verdict: javac 27.0.1.1 reject h=15302eddc747dfd8 compiler.err.enum.annotation.must.be.enum.constant@8:17
enum Mode {
    ON, OFF;
    static final Mode DEFAULT = ON;
}
@interface Switch { Mode value(); }
class Holder {
    @Switch(Mode.DEFAULT)
    //~^ J15031 enum-typed-field
    void mode() {}
}
