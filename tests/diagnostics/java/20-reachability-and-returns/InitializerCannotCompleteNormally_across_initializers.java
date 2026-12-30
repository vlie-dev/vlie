//! verdict: javac 27.0.1.1 reject h=10ee6e864b9ef6d7 compiler.err.initializer.must.be.able.to.complete.normally@3:5 compiler.err.unreachable.stmt@5:5 compiler.err.unreachable.stmt@7:5 compiler.err.unreachable.stmt@12:5 compiler.err.initializer.must.be.able.to.complete.normally@14:5 compiler.err.initializer.must.be.able.to.complete.normally@19:5 compiler.err.unreachable.stmt@21:9 compiler.err.initializer.must.be.able.to.complete.normally@29:5 compiler.err.unreachable.stmt@31:22 compiler.err.unreachable.stmt@36:26 compiler.err.initializer.must.be.able.to.complete.normally@44:13 compiler.err.initializer.must.be.able.to.complete.normally@51:13 compiler.err.unreachable.stmt@53:17
class NextInitializerIsUnreachable {
    static { while (true) {} }
    //~^ J20002 infinite-loop
    static { while (true) {} }
    //~^ J20001 after-dead-initializer
    static { }
    //~^ J20001 after-dead-initializer
}

class StaticInitializersComeFirst {
    { throw new Error(); }
    //~^ J20001 after-dead-initializer
    static { while (true) {} }
    //~^ J20002 infinite-loop
}

class FieldAfterDeadInitializer {
    { for (;;) {} }
    //~^ J20002 infinite-loop
    int first, second;
    //~^ J20001 after-dead-initializer
    { }
}

enum ConstantsComeFirst {
    ONE;

    static { while (true) {} }
    //~^ J20002 infinite-loop
    static final int LAST = 1;
    //~^ J20001 after-dead-initializer
}

class StatementAfterThrowRecovers {
    { throw new Error(); new Object(); }
    //~^ J20001 after-jump
    int later;
}

class ClassesInBodies {
    void anonymous() {
        new Object() {
            { while (true) {} }
            //~^ J20002 infinite-loop
        };
    }

    void local() {
        class Local {
            { for (; true; ) {} }
            //~^ J20002 infinite-loop
            int after;
            //~^ J20001 after-dead-initializer
        }
    }
}

class CompletingBlocksKeepLiveness {
    int before;
    static { }
    { }
    static int last;
}
