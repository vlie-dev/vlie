//! verdict: javac 27.0.1.1 reject h=f6a5183c8e2b0c23 compiler.err.flows.through.to.pattern@7:18 compiler.err.flows.through.to.pattern@16:18
class T {
    void a(Object o) {
        switch (o) {
            case String s:
                System.out.println();
            case Integer x:
//               ^^^^^^^^^ J22009 group-falls-into-binding-pattern
                break;
            default: break;
        }
    }
    void b(Object o) {
        switch (o) {
            case null:
            case String s:
//               ^^^^^^^^ J22009 null-label-falls-into-binding-pattern
                break;
            default: break;
        }
    }
}
