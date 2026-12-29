//! tests: J32004 read-in-lambda-or-class
//! expect: none
//! xlint: try
//! verdict: javac 27.0.1.1 accept h=52654a0fb408f96e
// Each resource is read by a name that resolves to its variable: in a
// lambda, an anonymous class, a local class's field initializer, a later
// resource's initializer, and an anonymous class nested in another.
class Readers {
    void inLambda() throws Exception {
        try (AutoCloseable a = lock()) {
            Runnable r = () -> System.out.println(a);
        }
    }

    void inAnonymousClass() throws Exception {
        try (AutoCloseable a = lock()) {
            new Object() {
                public String toString() {
                    return "" + a;
                }
            };
        }
    }

    void inLocalClass() throws Exception {
        try (AutoCloseable a = lock()) {
            class L {
                Object o = a;
            }
        }
    }

    void inLambdaArgumentOfGenericCalls() throws Exception {
        try (AutoCloseable out = lock()) {
            Object r = java.util.Optional.of("x")
                    .map(f -> java.util.Objects.hash(f, out))
                    .map(h -> h + 1)
                    .orElse(null);
        }
    }

    void laterResource() throws Exception {
        try (AutoCloseable a = lock(); AutoCloseable b = a) {
            b.toString();
        }
    }

    void nestedAnonymousClass() throws Exception {
        try (AutoCloseable a = lock()) {
            new Object() {
                void f() {
                    new Object() {
                        void g() {
                            a.toString();
                        }
                    };
                }
            };
        }
    }

    static AutoCloseable lock() {
        return null;
    }
}
