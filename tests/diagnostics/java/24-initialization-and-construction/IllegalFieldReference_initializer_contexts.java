//! tests: J24001 self-reference
//! tests: J24001 forward-reference
//! verdict: javac 27.0.1.1 reject h=8a4fa279a4b066ef compiler.err.illegal.self.ref@5:23 compiler.err.illegal.forward.ref@8:9 compiler.err.illegal.forward.ref@14:17
class C {
    static int self = self;
//                    ^ J24001 self-reference
    {
        later += 1;
//      ^ J24001 forward-reference
    }
    int later = 2;
}
interface I {
    int first = second;
//              ^ J24001 forward-reference
    int second = 2;
}
