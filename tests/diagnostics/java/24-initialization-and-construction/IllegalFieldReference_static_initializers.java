//! tests: J24001 forward-reference
//! verdict: javac 27.0.1.1 reject h=f957c4dee0644b2f compiler.err.illegal.forward.ref@4:20 compiler.err.illegal.forward.ref@9:20
class C {
    static int a = b + 1;
//                 ^ J24001 forward-reference
    static int qualified = C.b;
    static int assigned = (b = 3);
    static {
        int read = b;
//                 ^ J24001 forward-reference
        int qualifiedRead = C.b;
        b = 4;
    }
    static int b = 2;
}
