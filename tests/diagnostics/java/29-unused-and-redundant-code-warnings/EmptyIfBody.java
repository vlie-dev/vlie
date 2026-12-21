//! tests: J29001 if-controls-an-empty-statement
//! xlint: empty
//! verdict: javac 25.0.5 accept h=c11f5310c1cd9102 compiler.warn.empty.if@6:20
class Checks {
    void run(int x) {
        if (x > 1) ;
        //~^ J29001 if-controls-an-empty-statement
    }
}
