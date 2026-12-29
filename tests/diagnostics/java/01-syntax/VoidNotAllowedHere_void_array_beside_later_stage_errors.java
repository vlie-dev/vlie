//! verdict: javac 27.0.1.1 reject h=671f5ec0c2d0fb8b compiler.err.void.not.allowed.here@4:12 compiler.err.expected@4:16 compiler.err.expected3@4:18 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@6:13
// javac's parser rejects `void[]`, so the file is attributed no further.
class Voids {
    void m(void[] a) {}
//~^ J01072 void-array-beside-later-stage-errors
    int x = "s";
//~^ J08001
}
