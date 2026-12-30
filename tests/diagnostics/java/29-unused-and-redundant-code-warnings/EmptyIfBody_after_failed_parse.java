//! tests: J29001 after-failed-parse
//! xlint: empty
//! verdict: javac 27.0.1.1 reject h=960cfc696d6cc372 compiler.warn.empty.if@8:20 compiler.err.illegal.start.of.expr@10:21
// javac warns of an empty `if` body while it attributes, which it never
// does once the parse failed.
class Checks {
    void run(int x) {
        if (x > 1) ;
//~^ J29001
        int y = 1 + ;
//~^ J01008
    }
}
