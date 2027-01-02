//! tests: J13011 implicit-final-record
//! tests: J13011 local-final-class
//! verdict: javac 27.0.1.1 reject h=804cb4648699ce21 compiler.err.cant.inherit.from.final@5:26 compiler.err.cant.inherit.from.final@10:33
record Point() {}
class FromRecord extends Point {}
//~^ J13011 implicit-final-record
class LocalUse {
    void body() {
        final class Base {}
        class FromLocal extends Base {}
        //~^ J13011 local-final-class
    }
}
