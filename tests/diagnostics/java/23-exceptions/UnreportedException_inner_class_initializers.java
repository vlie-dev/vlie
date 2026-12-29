//! tests: J23001 anonymous-class-instance-initializer
//! tests: J23001 anonymous-class-field-initializer
//! tests: J23001 local-class-instance-initializer
//! tests: J23001 local-class-field-initializer
//! tests: J23001 anonymous-class-in-an-anonymous-class-method
//! verdict: javac 27.0.1.1 reject h=a5bfdd2333384485 compiler.err.unreported.exception.need.to.catch.or.throw@15:21 compiler.err.unreported.exception.need.to.catch.or.throw@20:28 compiler.err.unreported.exception.need.to.catch.or.throw@25:21 compiler.err.unreported.exception.need.to.catch.or.throw@28:28 compiler.err.unreported.exception.need.to.catch.or.throw@35:29
class Loader {
    static int read() throws Exception {
        return 1;
    }

    void load() {
        Object first = new Object() {
            {
                read();
//~^ J23001 anonymous-class-instance-initializer
            }
        };
        Object second = new Object() {
            int size = read();
//~^ J23001 anonymous-class-field-initializer
        };
        class Cache {
            {
                read();
//~^ J23001 local-class-instance-initializer
            }
            int size = read();
//~^ J23001 local-class-field-initializer
        }
        Object outer = new Object() {
            void refresh() {
                Object inner = new Object() {
                    {
                        read();
//~^ J23001 anonymous-class-in-an-anonymous-class-method
                    }
                };
            }
        };
    }
}
