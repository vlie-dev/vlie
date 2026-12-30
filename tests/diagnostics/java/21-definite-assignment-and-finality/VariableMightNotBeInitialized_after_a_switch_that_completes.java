//! tests: J21001 read-after-switch-expression-that-completes
//! tests: J21002 assigned-after-switch-expression-that-completes
//! tests: J21003 assigned-in-loop-in-switch-expression-that-completes
//! verdict: javac 27.0.1.1 reject h=fbbb79f0733dbd2a compiler.err.switch.expression.no.result.expressions@12:17 compiler.err.switch.expression.completes.normally@12:38 compiler.err.switch.expression.no.result.expressions@20:17 compiler.err.switch.expression.completes.normally@20:39 compiler.err.var.might.not.have.been.initialized@23:16 compiler.err.not.exhaustive.details@29:17 compiler.err.switch.expression.completes.normally@29:67 compiler.err.not.exhaustive.details@37:17 compiler.err.switch.expression.completes.normally@37:62 compiler.err.var.might.not.have.been.initialized@40:16 compiler.err.switch.expression.completes.normally@46:68 compiler.err.var.might.not.have.been.initialized@48:16 compiler.err.switch.expression.no.result.expressions@54:17 compiler.err.rule.completes.normally@54:42 compiler.err.var.might.not.have.been.initialized@57:16 compiler.err.switch.expression.no.result.expressions@63:17 compiler.err.rule.completes.normally@63:43 compiler.err.var.might.not.have.been.initialized@66:16 compiler.err.switch.expression.no.result.expressions@72:17 compiler.err.rule.completes.normally@72:49 compiler.err.switch.expression.no.result.expressions@80:17 compiler.err.switch.expression.completes.normally@80:45 compiler.err.switch.expression.no.result.expressions@89:17 compiler.err.switch.expression.completes.normally@89:46 compiler.err.var.might.already.be.assigned@92:9 compiler.err.switch.expression.no.result.expressions@99:17 compiler.err.rule.completes.normally@99:49 compiler.err.var.might.already.be.assigned@102:9 compiler.err.switch.expression.no.result.expressions@111:17 compiler.err.switch.expression.completes.normally@111:46 compiler.err.var.might.not.have.been.initialized@114:16 compiler.err.switch.expression.no.result.expressions@120:17 compiler.err.switch.expression.completes.normally@120:38 compiler.err.switch.expression.completes.normally@132:59 compiler.err.var.might.not.have.been.initialized@134:16 compiler.err.switch.expression.no.result.expressions@140:17 compiler.err.switch.expression.completes.normally@140:40 compiler.err.switch.expression.no.result.expressions@148:33 compiler.err.switch.expression.completes.normally@148:61 compiler.err.switch.expression.no.result.expressions@155:33 compiler.err.var.might.be.assigned.in.loop@155:55 compiler.err.switch.expression.completes.normally@155:62 compiler.err.switch.expression.no.result.expressions@166:17 compiler.err.switch.expression.completes.normally@166:38 compiler.err.switch.expression.no.result.expressions@176:17 compiler.err.switch.expression.completes.normally@176:39 compiler.err.var.might.not.have.been.initialized@179:5
// When the groups of a switch expression miss a value, javac takes the path out
// of the last one as dead: every local is definitely assigned and definitely
// unassigned along it. When they cover the selector, and past the block of a
// rule, the state at the end of the arm reaches the code after the switch.
class SwitchThatCompletes {
    int groupOfSomeValues(int v) {
        int x;
        int r = switch (v) { case 1: };
//~^ J20006
//~^^ J20007
        return x;
    }

    int groupOfEveryValue(int v) {
        int x;
        int r = switch (v) { default: };
//~^ J20006
//~^^ J20007
        return x;
//~^ J21001
    }

    int groupAfterAValue(int v) {
        int x;
        int r = switch (v) { case 1: x = 1; yield 1; case 2: v++; };
//~^ J20006
//~^^ J22001
        return x;
    }

    int groupAfterAValueThatAssignsNothing(int v) {
        int x;
        int r = switch (v) { case 1: yield 1; case 2: x = 2; };
//~^ J20006
//~^^ J22001
        return x;
//~^ J21001
    }

    int groupAfterAValueWithDefault(int v) {
        int x;
        int r = switch (v) { case 1: x = 1; yield 1; default: v++; };
//~^ J20006
        return x;
//~^ J21001
    }

    int ruleOfSomeValues(int v) {
        int x;
        int r = switch (v) { case 1 -> { } };
//~^ J20006
//~^^ J20007
        return x;
//~^ J21001
    }

    int ruleOfEveryValue(int v) {
        int x;
        int r = switch (v) { default -> { } };
//~^ J20006
//~^^ J20007
        return x;
//~^ J21001
    }

    int ruleThatAssigns(int v) {
        int x;
        int r = switch (v) { case 1 -> { x = 1; } };
//~^ J20006
//~^^ J20007
        return x;
    }

    int finalAssignedInSomeValues(int v) {
        final int x;
        int r = switch (v) { case 1: x = 1; };
//~^ J20006
//~^^ J20007
        x = 2;
        return x;
    }

    int finalAssignedInEveryValue(int v) {
        final int x;
        int r = switch (v) { default: x = 1; };
//~^ J20006
//~^^ J20007
        x = 2;
//~^ J21002
        return x;
    }

    int finalAssignedInARule(int v) {
        final int x;
        int r = switch (v) { case 1 -> { x = 1; } };
//~^ J20006
//~^^ J20007
        x = 2;
//~^ J21002
        return x;
    }

    enum E { A, B }

    int groupsOfEveryConstant(E e) {
        int x;
        int r = switch (e) { case A: case B: };
//~^ J20006
//~^^ J20007
        return x;
//~^ J21001
    }

    int groupsOfSomeConstants(E e) {
        int x;
        int r = switch (e) { case A: };
//~^ J20006
//~^^ J20007
        return x;
    }

    sealed interface S permits P, Q { }
    record P() implements S { }
    record Q() implements S { }

    int groupsOfEverySubclass(S s) {
        int x;
        int r = switch (s) { case P p: yield 1; case Q q: };
//~^ J20006
        return x;
//~^ J21001
    }

    int groupsOfSomeSubclasses(S s) {
        int x;
        int r = switch (s) { case Q q: };
//~^ J20006
//~^^ J20007
        return x;
    }

    void finalAssignedInALoop(int v) {
        final int x;
        while (v > 0) { int r = switch (v) { case 1: x = 1; }; }
//~^ J20006
//~^^ J20007
    }

    void finalAssignedInALoopForEveryValue(int v) {
        final int x;
        while (v > 0) { int r = switch (v) { default: x = 1; }; }
//~^ J20006
//~^^ J20007
//~^^^ J21003
    }
}

class FieldAfterSomeValues {
    final int field;

    FieldAfterSomeValues(int v) {
        int r = switch (v) { case 1: };
//~^ J20006
//~^^ J20007
    }
}

class FieldAfterEveryValue {
    final int field;

    FieldAfterEveryValue(int v) {
        int r = switch (v) { default: };
//~^ J20006
//~^^ J20007
    }
//~^ J21001
}
