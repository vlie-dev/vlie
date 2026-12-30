//! verdict: javac 27.0.1.1 reject h=45d2dd87e8bdf20b compiler.err.switch.expression.no.result.expressions@4:16 compiler.err.rule.completes.normally@4:40 compiler.err.rule.completes.normally@4:54 compiler.err.switch.expression.no.result.expressions@11:16 compiler.err.switch.expression.completes.normally@15:9
class T {
    int rules(int y) {
        return switch (y) { case 1 -> {} default -> {} };
//             ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^ J20007 arms-complete-normally
//~^^ J20006
//~^^^ J20006
    }

    int groups(int y) {
        return switch (y) {
//~^ J20007
            case 1:
            default:
        };
//      ^ J20006
    }
}
