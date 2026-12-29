//! tests: J20002 outer-loop-break
//! tests: J20002 constant-condition-with-break
//! tests: J20002 caught-throw-leaves-loop
//! tests: J20002 finally-break-leaves-loop
//! tests: J20002 non-constant-loop-condition
//! tests: J20002 false-constant-condition
//! tests: J20002 wrapping-constant-condition-false
//! expect: none
//! verdict: javac 27.0.1.1 accept h=33f3581be5bbd6a0
class OuterLoopBreak {
    { outer: while (true) { for (;;) { break outer; } } }
    static { done: for (; true; ) { switch (1) { default: break done; } } }
}

class ConstantConditionWithBreak {
    static final boolean FOREVER = true;
    static boolean stop;
    static { while (FOREVER) { if (stop) break; } }
}

class CaughtThrow {
    { for (;;) { try { throw new Error(); } catch (Error e) { break; } } }
}

class FinallyBreak {
    { while (true) { try { throw new Error(); } finally { break; } } }
}

class NonConstantCondition {
    static boolean forever = true;
    static { while (forever) { } }
}

class FalseConstantCondition {
    static final int ONE = 1;
    { do { } while (ONE == 2); }
}

class WrappedConditionIsFalse {
    { do { } while (2147483647 + 1 > 0); }
}
