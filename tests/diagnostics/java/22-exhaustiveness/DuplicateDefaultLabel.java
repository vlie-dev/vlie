//! verdict: javac 27.0.1.1 reject h=290712a026a679b3 compiler.err.duplicate.default.label@7:13 compiler.err.duplicate.default.label@14:13
class T {
    String a(int arg) {
        switch (arg) {
            case 0: return "zero";
            default: return "??";
            default: return "??";
//          ^^^^^^^ J22005 second-default
        }
    }
    void b(Integer i) {
        switch (i) {
            case null, default -> {}
            default -> {}
//          ^^^^^^^ J22005 default-after-case-null-default
        }
    }
}
