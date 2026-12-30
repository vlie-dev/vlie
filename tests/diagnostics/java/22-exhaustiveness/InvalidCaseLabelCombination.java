//! verdict: javac 27.0.1.1 reject h=61aef2045071203f compiler.err.invalid.case.label.combination@5:24 compiler.err.invalid.case.label.combination@12:21 compiler.err.invalid.case.label.combination@19:21
class T {
    void a(Integer i) {
        switch (i) {
            case null, 1: break;
//                     ^ J22011 null-with-constant
            default: break;
        }
    }
    void b(Integer i) {
        switch (i) {
            case 2, null: break;
//                  ^^^^ J22011 constant-with-null
            default: break;
        }
    }
    void c(Integer i) {
        switch (i) {
            case 1, Integer x -> {}
//                  ^^^^^^^^^ J22011 constant-with-pattern
        }
    }
}
