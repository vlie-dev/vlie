//! verdict: javac 27.0.1.1 reject h=f4c916aae7de9c11 compiler.err.repeated.interface@5:41
class Use {
    void body() {
        interface Action {}
        class Repeat implements Action, Action {}
        //~^ J13003 local-interface-repeated
    }
}
