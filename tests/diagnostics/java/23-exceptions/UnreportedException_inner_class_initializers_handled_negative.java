//! tests: J23001 inner-class-initializer-handled-where-created
//! expect: none
//! verdict: javac 27.0.1.1 accept h=b37bdbfa1e888fad
class Loader {
    static int read() throws Exception {
        return 1;
    }

    void caught() {
        try {
            Object first = new Object() {
                {
                    read();
                }
                int size = read();
            };
        } catch (Exception e) {
        }
    }

    void declared() throws Exception {
        Object second = new Object() {
            int size = read();
        };
        Object outer = new Object() {
            void refresh() throws Exception {
                Object inner = new Object() {
                    {
                        read();
                    }
                };
            }
        };
    }

    void constructors() {
        class Cache {
            Cache() throws Exception {
            }

            {
                read();
            }

            int size = read();
        }
    }
}
