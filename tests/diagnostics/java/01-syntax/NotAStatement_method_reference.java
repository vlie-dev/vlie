//! tests: J01073 method-reference
//! verdict: javac 27.0.1.1 reject h=5fc14c2b2672bf12 compiler.err.not.stmt@6:9 compiler.err.not.stmt@11:9
// javac's tree of a method reference stands at its first token, not at `::`.
class Main {
    void oneLine() {
        Main::new;
//~^ J01073
    }

    void severalLines(Main other) {
        other
//~^ J01073
            ::toString;
    }
}
