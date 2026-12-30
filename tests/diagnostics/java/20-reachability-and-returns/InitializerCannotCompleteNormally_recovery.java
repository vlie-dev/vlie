//! tests: J20002 revived-statement
//! tests: J20002 revived-break-leaves-loop
//! tests: J20008 revived-finally
//! xlint: finally
//! verdict: javac 27.0.1.1 reject h=603ea81a5724083b compiler.err.unreachable.stmt@7:26 compiler.err.unreachable.stmt@13:42 compiler.err.unreachable.stmt@18:32 compiler.err.initializer.must.be.able.to.complete.normally@23:5 compiler.err.unreachable.stmt@23:26 compiler.err.initializer.must.be.able.to.complete.normally@29:5 compiler.err.unreachable.stmt@29:26 compiler.err.unreachable.stmt@36:35 compiler.err.unreachable.stmt@43:19
class StatementAfterThrowRevives {
    { throw new Error(); new Object(); }
    //~^ J20001 after-jump
}

class RevivedBranch {
    boolean flag;
    { if (flag) { throw new Error(); int revived; } else throw new Error(); }
    //~^ J20001 after-jump
}

class RevivedBreakLeavesLoop {
    { while (true) { continue; break; } }
    //~^ J20001 after-jump
}

class DeadAgain {
    { throw new Error(); new Object(); throw new Error(); }
    //~^ J20002 always-throws
    //~^^ J20001 after-jump
}

class EmptyStatementRevivesNothing {
    { throw new Error(); ; }
    //~^ J20002 always-throws
    //~^^ J20001 empty-statement-after-jump
}

class RevivedFinally {
    void run(int x) {
        try { } finally { return; x++; }
        //~^ J20001 after-jump
    }
}

class EmptyStatementAfterReturn {
    int run() {
        return 1; ;
        //~^ J20001 empty-statement-after-jump
    }

    { ; }
}
