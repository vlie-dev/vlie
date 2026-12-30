//! tests: J02001 reported-at-var
//! verdict: javac 27.0.1.1 reject h=1f474199897604e2 compiler.err.restricted.type.not.allowed.compound@5:9
class C {
    void m() {
        var x =
        //~^ J02001 reported-at-var
            1,
            y = 2;
    }
}
