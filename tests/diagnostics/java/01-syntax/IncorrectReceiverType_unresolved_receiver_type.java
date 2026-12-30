//! tests: J01097 unresolved-receiver-type
//! verdict: javac 27.0.1.1 reject h=d2164262895daf5e compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@4:14
class Receivers {
    void run(Missing this) {} //~ J06007
}
