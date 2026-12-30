//! verdict: javac 27.0.1.1 reject h=cee04e32f8045610 compiler.err.initializer.must.be.able.to.complete.normally@4:5 compiler.err.initializer.must.be.able.to.complete.normally@9:5 compiler.err.initializer.must.be.able.to.complete.normally@14:5 compiler.err.initializer.must.be.able.to.complete.normally@20:5 compiler.err.initializer.must.be.able.to.complete.normally@25:5 compiler.err.initializer.must.be.able.to.complete.normally@31:5
class ConstantVariableCondition {
    static final boolean FOREVER = true;
    static { while (FOREVER) { } }
    //~^ J20002 infinite-loop
}

class TryFinallyThrows {
    { try { throw new Error(); } finally { } }
    //~^ J20002 always-throws
}

class ForTrueCondition {
    { for (; true; ) { } }
    //~^ J20002 infinite-loop
}

class SwitchAlwaysThrows {
    int x;
    { switch (x) { default: throw new Error(); } }
    //~^ J20002 always-throws
}

class BreakOfInnerLoop {
    { while (true) { for (;;) { break; } } }
    //~^ J20002 infinite-loop
}

class BreakOfInnerSwitch {
    int x;
    { while (true) { switch (x) { default: break; } } }
    //~^ J20002 infinite-loop
}

class BreakOfOuterLoop {
    { outer: while (true) { for (;;) { break outer; } } }
    static { done: for (; true; ) { switch (1) { default: break done; } } }
}

class ConstantConditionWithBreak {
    static final boolean FOREVER = true;
    static boolean stop;
    static { while (FOREVER) { if (stop) break; } }
}

class CaughtThrowLeavesLoop {
    { for (;;) { try { throw new Error(); } catch (Error e) { break; } } }
}

class FinallyBreakLeavesLoop {
    { while (true) { try { throw new Error(); } finally { break; } } }
}

class NonConstantCondition {
    static boolean forever = true;
    static { while (forever) { } }
}
