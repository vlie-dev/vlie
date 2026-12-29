//! tests: J11010 anonymous-interface-with-arguments
//! verdict: javac 27.0.1.1 reject h=8a46ef5450630e1f compiler.err.anon.class.impl.intf.no.args@4:34
class Launcher {
    Runnable task = new Runnable(3) {
//~^ J11010 anonymous-interface-with-arguments
        public void run() {
        }
    };
}
