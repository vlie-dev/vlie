//! verdict: javac 27.0.1.1 reject h=e5457d0d702079e6 compiler.err.unreachable.stmt@13:9 compiler.err.missing.ret.stmt@15:5 compiler.err.unreachable.stmt@20:9 compiler.err.missing.ret.stmt@22:5 compiler.err.unreachable.stmt@27:9 compiler.err.missing.ret.stmt@29:5 compiler.err.unreachable.stmt@34:9 compiler.err.missing.ret.stmt@36:5 compiler.err.unreachable.stmt@41:9 compiler.err.missing.ret.stmt@43:5 compiler.err.unreachable.stmt@48:9 compiler.err.missing.ret.stmt@51:5 compiler.err.unreachable.stmt@56:9 compiler.err.unreachable.stmt@62:9 compiler.err.unreachable.stmt@69:13 compiler.err.unreachable.stmt@78:9 compiler.err.unreachable.stmt@84:9 compiler.err.missing.ret.stmt@86:5 compiler.err.unreachable.stmt@91:9 compiler.err.missing.ret.stmt@93:5 compiler.err.unreachable.stmt@100:17 compiler.err.unreachable.stmt@106:17 compiler.err.rule.completes.normally@108:13 compiler.err.unreachable.stmt@117:17 compiler.err.switch.expression.completes.normally@119:9 compiler.err.unreachable.stmt@127:17
// A statement javac reports as unreachable is followed by code it takes as
// reachable again, but only a statement that starts a path of its own there,
// a loop, an `if` without `else` or a `switch`, lets control reach the end
// of the body. javac asks for the missing value only then.
import java.util.List;

class MissingReturnAfterDeadCode {
    static void run() {}

    int whileLoop(boolean c) {
        return 1;
        while (c) { }
//      ^ J20001
    }
//  ^ J20003 after-dead-code

    int forEachLoop(List<String> names) {
        return 1;
        for (String name : names) { }
//      ^ J20001
    }
//  ^ J20003

    int ifWithoutElse(boolean c) {
        return 1;
        if (c) { }
//      ^ J20001
    }
//  ^ J20003

    int switchWithoutDefault(int x) {
        return 1;
        switch (x) { case 1: }
//      ^ J20001
    }
//  ^ J20003

    int labeledBreak() {
        return 1;
        out: { break out; }
//      ^ J20001
    }
//  ^ J20003

    int laterStatement(boolean c) {
        return 1;
        run();
//      ^ J20001
        while (c) { }
    }
//  ^ J20003

    int plainStatement() {
        return 1;
        run();
//      ^ J20001
    }

    int doLoop(boolean c) {
        return 1;
        do { run(); } while (c);
//      ^ J20001
    }

    int deadBranches(boolean c) {
        if (c) {
            return 1;
            run();
//          ^ J20001
        } else {
            return 2;
        }
    }

    int branchWithElse(boolean c) {
        return 1;
        if (c) { run(); } else { return 2; }
//      ^ J20001
    }

    int elseCompletes(boolean c) {
        return 1;
        if (c) { return 2; } else { run(); }
//      ^ J20001
    }
//  ^ J20003

    int tryCatch() {
        return 1;
        try { run(); } catch (RuntimeException e) { }
//      ^ J20001
    }
//  ^ J20003

    int switchRule(int x, boolean c) {
        return switch (x) {
            case 1 -> {
                yield 1;
                run();
//              ^ J20001
            }
            case 2 -> {
//                    ^ J20006
                yield 1;
                while (c) { }
//              ^ J20001
            }
            default -> 0;
        };
    }

    int switchGroup(int x, boolean c) {
        return switch (x) {
            default:
                yield 1;
                while (c) { }
//              ^ J20001
        };
//      ^ J20006 arm-after-dead-code
    }

    int switchGroupPlain(int x) {
        return switch (x) {
            default:
                yield 1;
                run();
//              ^ J20001
        };
    }
}
