//! verdict: javac 27.0.1.1 reject h=e85b83eb743950a5 compiler.err.flows.through.from.pattern@5:18 compiler.err.flows.through.from.pattern@12:29
class T {
    void a(Object o) {
        switch (o) {
            case String str:
//               ^^^^^^^^^^ J22010 empty-binding-group-falls-into-next
            default: break;
        }
    }
    void b(Integer i) {
        switch (i) {
            case Integer x, null -> {}
//                          ^^^^ J22010 binding-pattern-with-other-labels
        }
    }
}
