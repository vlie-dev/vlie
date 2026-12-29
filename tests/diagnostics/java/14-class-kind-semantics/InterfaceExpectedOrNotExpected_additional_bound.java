//! verdict: javac 27.0.1.1 reject h=a0041817baf20579 compiler.err.intf.expected.here@7:23
class Bounds {
    interface Named { }
    static class Base { }
    static class Other { }

    <T extends Base & Other> void take(T value) { }
//~^ J14009 class-as-additional-bound
}
