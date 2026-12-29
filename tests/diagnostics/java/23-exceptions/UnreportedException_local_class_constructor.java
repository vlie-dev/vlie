//! tests: J23001 local-class-constructor
//! verdict: javac 27.0.1.1 reject h=6aedafb2cef46d82 compiler.err.unreported.exception.need.to.catch.or.throw@8:22
class Outer {
    static void risky() throws Exception {}
    void m() {
        class Local {
            Local() {
                risky();
//              ^^^^^^^ J23001 local-class-constructor
            }
            Local(int x) throws Exception {
                risky();
            }
            Local(String s) {
                try {
                    risky();
                } catch (Exception e) {
                }
            }
        }
    }
}
