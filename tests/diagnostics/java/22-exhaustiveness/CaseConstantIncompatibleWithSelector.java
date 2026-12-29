//! verdict: javac 27.0.1.1 reject h=902e9fbfb40edd7e compiler.err.not.exhaustive.statement.details@5:9 compiler.err.constant.label.not.compatible@7:18 compiler.err.constant.label.not.compatible@13:18 compiler.err.constant.label.not.compatible@20:18
class T {
    static final int K = 3;
    void a(Object o) {
        switch (o) {
//~^ J22002
            case 0:
//               ^ J22013 int-constant-on-object
        }
    }
    void b(CharSequence s) {
        switch (s) {
            case "x": break;
//               ^^^ J22013 string-constant-on-charsequence
            default:
        }
    }
    void c(Object o) {
        switch (o) {
            case K -> {}
//               ^ J22013 int-constant-on-object
            default -> {}
        }
    }
}
