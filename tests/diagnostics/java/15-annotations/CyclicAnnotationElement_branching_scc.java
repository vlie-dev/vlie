//! tests: J15001 branching-mutual-scc
//! verdict: javac 27.0.1.1 reject h=e96a3eb14f61a338 compiler.err.cyclic.annotation.element@4:10 compiler.err.cyclic.annotation.element@7:11 compiler.err.cyclic.annotation.element@14:12
@interface Hub {
    Left leftFirst();
    //~^ J15001 branching-mutual-scc
    Left leftDuplicate();
    Right rightBranch();
    //~^ J15001 branching-mutual-scc
}
@interface Left { Hub back(); }
@interface Right { Hub[] back(); }

@interface CrossA {
    CrossB b();
    //~^ J15001 branching-mutual-scc
    CrossC c();
}
@interface CrossB {
    CrossA a();
    CrossC c();
}
@interface CrossC {
    CrossA a();
}
