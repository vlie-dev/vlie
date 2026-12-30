//! tests: J30001 override-in-local-or-anonymous-class
//! verdict: javac 27.0.1.1 accept h=2934568bab32a3d9 compiler.warn.has.been.deprecated.for.removal@9:28 compiler.warn.has.been.deprecated.for.removal@14:28 compiler.warn.has.been.deprecated.for.removal@25:24
// `finalize()`, which `Object` deprecates for removal, overridden in an
// anonymous class in a method and in a field initializer, and a local
// class.
class Finalizers {
    void m() {
        Object a = new Object() {
            protected void finalize() {}
            //~^ J30001 override-in-local-or-anonymous-class
        };

        class Local {
            protected void finalize() {}
            //~^ J30001 override-in-local-or-anonymous-class
        }
    }
}

class Holder {
    Runnable r = new Runnable() {
        public void run() {}

        @Override
        protected void finalize() {}
        //~^ J30001 override-in-local-or-anonymous-class
    };
}
