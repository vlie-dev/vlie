//! tests: J01004 file-ends-in-an-unclosed-comment
//! at: J01004@9:1
//! verdict: javac 27.0.1.1 reject h=22dc958a7a422e3b compiler.err.unclosed.comment@5:5 compiler.err.premature.eof@9:1
class Checks {
    /*
    //~^ J00005
    void run() { }
}
