//! verdict: javac 25.0.5 reject h=1237be04b70d2958 compiler.err.restricted.type.not.allowed.array@4:9
class C {
    void m() {
        var a[];
//~^ J02003 brackets-hide-missing-initializer
    }
}
