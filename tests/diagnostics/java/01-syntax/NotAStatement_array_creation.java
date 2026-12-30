//! verdict: javac 27.0.1.1 reject h=a5216c3b6ea48377 compiler.err.not.stmt@4:9 compiler.err.not.stmt@5:9
class A {
    void m() {
        new int[3]; //~ J01073 array-creation
        new int[] {1}; //~ J01073 array-creation
    }
}
