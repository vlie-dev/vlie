//! verdict: javac 27.0.1.1 reject h=750e4ff03b86cef6 compiler.err.unconditional.pattern.and.default@6:13 compiler.err.unconditional.pattern.and.default@13:18 compiler.err.unconditional.pattern.and.default@20:24 compiler.err.unconditional.pattern.and.default@27:13
class T {
    void a(Object o) {
        switch (o) {
            case Object obj: break;
            default: break;
//          ^^^^^^^ J22007 default-after-unconditional-pattern
        }
    }
    void b(Object o) {
        switch (o) {
            default: break;
            case Object obj: break;
//               ^^^^^^^^^^ J22007 unconditional-pattern-after-default
        }
    }
    void c(Object o) {
        switch (o) {
            case Object obj -> {}
            case null, default -> {}
//                     ^^^^^^^ J22007 default-after-unconditional-pattern
        }
    }
    void d(String s) {
        switch (s) {
            case String t: break;
            default: break;
//          ^^^^^^^ J22007 default-after-unconditional-pattern
        }
    }
}
