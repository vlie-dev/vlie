//! tests: J21010 unresolved-resource
//! verdict: javac 27.0.1.1 reject h=414d1703383299bd compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@7:14 compiler.err.cant.resolve.location(compiler.misc.location.1,kindname.variable)@8:19
// What an unresolved resource names isn't known to be reassigned, so only the
// name is reported.
class Unknown {
    void open(Unknown other) {
        try (missing) {} //~ J06004
        try (other.missing) {} //~ J06006
    }
}
