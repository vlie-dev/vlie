//! tests: J28023 constructor-of-one-bound
//! expect: none
//! options: -Xdoclint:reference
//! verdict: javac 27.0.1.1 accept h=3e60cc4843f6fc17
/** Holds. */
class Negative {
    /** {@link T#Base(int)} {@link T#Base} */
    <T extends Base> void f() {}

    /** {@link T#base} {@link T#run()} */
    <T extends Base & Runnable> void g() {}

    static class Base {
        int base;

        Base(int a) {}
    }
}
