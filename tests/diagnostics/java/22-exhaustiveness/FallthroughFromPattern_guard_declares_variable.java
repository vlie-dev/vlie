//! tests: J22010 guard-declares-variable
//! verdict: javac 27.0.1.1 reject h=a90f2d7953976d5e compiler.err.flows.through.from.pattern@6:18
class T {
    void guard(Object o) {
        switch (o) {
            case Integer _ when o instanceof Number num:
//               ^^^^^^^^^ J22010 guard-declares-variable
            case String _:
                break;
            default: break;
        }
    }
}
