//! verdict: javac 27.0.1.1 reject h=c422e50d10a2074c compiler.err.initializer.must.be.able.to.complete.normally@4:5 compiler.err.initializer.must.be.able.to.complete.normally@10:5 compiler.err.initializer.must.be.able.to.complete.normally@15:5 compiler.err.initializer.must.be.able.to.complete.normally@20:5 compiler.err.initializer.must.be.able.to.complete.normally@25:5 compiler.err.initializer.must.be.able.to.complete.normally@30:5 compiler.err.initializer.must.be.able.to.complete.normally@35:5 compiler.err.initializer.must.be.able.to.complete.normally@41:5 compiler.err.initializer.must.be.able.to.complete.normally@46:5 compiler.err.initializer.must.be.able.to.complete.normally@52:5
class ConstantVariable {
    static final boolean FOREVER = true;
    static { while (FOREVER) { } }
    //~^ J20002 constant-variable-condition
}

class BinaryExpressionCondition {
    static final int ONE = 1;
    { do { } while (ONE + 1 == 2); }
    //~^ J20002 binary-constant-condition
}

class WrappingConstantCondition {
    { while (2147483647 + 1 < 0) { } }
    //~^ J20002 wrapping-constant-condition
}

class LibraryConstantCondition {
    { while (Integer.MAX_VALUE > 0) { } }
    //~^ J20002 library-constant-condition
}

class TrueForCondition {
    { for (; true; ) { } }
    //~^ J20002 true-for-condition
}

class ThrowingTry {
    { try { throw new Error(); } finally { } }
    //~^ J20002 try-finally-throws
}

class ThrowingFinally {
    { try { } finally { throw new Error(); } }
    //~^ J20002 finally-throws
}

class ThrowingSwitch {
    int x;
    { switch (x) { default: throw new Error(); } }
    //~^ J20002 switch-throws
}

class InnerLoopBreak {
    { while (true) { for (;;) { break; } } }
    //~^ J20002 inner-loop-break
}

class InnerSwitchBreak {
    int x;
    { while (true) { switch (x) { default: break; } } }
    //~^ J20002 inner-switch-break
}
