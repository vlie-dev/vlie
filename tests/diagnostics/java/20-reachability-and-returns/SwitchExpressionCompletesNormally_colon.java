//! verdict: javac 27.0.1.1 reject h=981b5a24a1b30ae2 compiler.err.switch.expression.completes.normally@7:9 compiler.err.switch.expression.completes.normally@14:9
class T {
    String a(int i) {
        return switch (i) {
            case 0: yield "";
            default:
        };
//      ^ J20006 colon-group-falls-off-the-end
    }
    String b(int i) {
        return switch (i) {
            case 0: yield "";
            default: System.out.println();
        };
//      ^ J20006 colon-group-falls-off-the-end
    }
}
