//! tests: J11003 anonymous-class-does-not-inherit-interface-static
//! expect: none
//! verdict: javac 27.0.1.1 accept h=7518dc58363c01cb
interface Log {
    static boolean check(int a) { return a > 0; }
    boolean isEnabled(String s);
}
class LogHost {
    private static boolean check(String s, int n) { return s != null && n > 0; }
    Log make() {
        return new Log() {
            @Override
            public boolean isEnabled(String s) {
                return check(s, 1);
            }
        };
    }
}
