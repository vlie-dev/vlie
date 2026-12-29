//! tests: J07001 doubly-nested-anonymous-class-in-static-method
//! expect: none
//! verdict: javac 27.0.1.1 accept h=bb14dacd4243c5bd
class Outer {
    static class Promise {
        Object channel() { return null; }
    }
    interface Listener {
        void onComplete();
    }
    static Promise make() {
        return new Promise() {
            void register() {
                Listener l = new Listener() {
                    @Override
                    public void onComplete() {
                        Object c = channel();
                        if (c == null) {}
                    }
                };
                l.onComplete();
            }
        };
    }
}
