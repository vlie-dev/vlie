//! tests: J22001 unresolved-selector
//! tests: J22002 unresolved-selector
//! verdict: javac 25.0.5 reject h=1be68ffa7b66a95d compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@5:11 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@8:12
class T {
    int f(Missing value) { //~ J06007
        return switch (value) { case String s -> 1; };
    }
    void g(Missing value) { //~ J06007
        switch (value) { case String s -> {} }
    }
}
