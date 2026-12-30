//! verdict: javac 27.0.1.1 reject h=ff626669e6d16bc0 compiler.err.restricted.type.not.allowed.compound@6:9 compiler.err.repeated.modifier@6:45
// javac's parser reports a repeated modifier as an ordinary error, which
// hides nothing.
class C {
    void m() {
        var a = 1, b = new Object() { final final int x = 1; };
//      ^^^ J02001 ordinary-parser-error-in-initializer
//                                          ^^^^^ J02008
    }
}
