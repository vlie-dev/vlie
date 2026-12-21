//! verdict: javac 25.0.5 reject h=05ed71595795e580 compiler.err.unreachable.stmt@8:13
class M {
    void outerMethod() {}

    class Inner {
        void unreachable() {
            return;
            outerMethod();
//          ^^^^^^^^^^^^^^ J20001 statement-after-return-in-member-class
        }
    }
}
