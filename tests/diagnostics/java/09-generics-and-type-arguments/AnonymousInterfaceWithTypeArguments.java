//! tests: J09018 anonymous-interface-with-type-arguments
//! verdict: javac 25.0.5 reject h=e757ebf7afc87b58 compiler.err.anon.class.impl.intf.no.typeargs@4:26
class Factory {
    Runnable task = new <Integer> Runnable() {
//~^ J09018 anonymous-interface-with-type-arguments
        public void run() {
        }
    };
}
