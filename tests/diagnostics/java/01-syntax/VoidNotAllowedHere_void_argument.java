//! tests: J01072 void-argument
//! verdict: javac 25.0.5 reject h=26b8873036797b6c compiler.err.void.not.allowed.here@7:29
class Checks {
    void m() { }

    void run() {
        System.out.println(m());
        //                 ^^^ J01072 void-argument
    }
}
