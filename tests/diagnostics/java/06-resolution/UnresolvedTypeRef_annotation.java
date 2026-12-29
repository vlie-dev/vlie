//! verdict: javac 27.0.1.1 reject h=38dcf02a7dac2305 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@3:6
class Anns {
    @Missing
//~^ J06007 unresolved-annotation-type
    void m() {}
}
