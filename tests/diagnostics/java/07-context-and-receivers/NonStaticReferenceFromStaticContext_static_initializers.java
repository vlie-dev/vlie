//! verdict: javac 27.0.1.1 reject h=cbe452a18013a9ab compiler.err.non-static.cant.be.ref(-,kindname.variable)@5:20 compiler.err.non-static.cant.be.ref(-,kindname.method)@7:20 compiler.err.non-static.cant.be.ref(-,kindname.method)@10:15 compiler.err.non-static.cant.be.ref(-,kindname.variable)@12:17 compiler.err.non-static.cant.be.ref(-,kindname.method)@14:9 compiler.err.non-static.cant.be.ref(-,kindname.variable)@23:37 compiler.err.non-static.cant.be.ref(-,kindname.variable)@26:28 compiler.err.non-static.cant.be.ref(-,kindname.method)@28:28 compiler.err.non-static.cant.be.ref(-,kindname.variable)@31:25 compiler.err.non-static.cant.be.ref(-,kindname.method)@33:17 compiler.err.non-static.cant.be.ref(-,kindname.variable)@37:25 compiler.err.non-static.cant.be.ref(-,kindname.method)@39:17 compiler.err.non-static.cant.be.ref(-,kindname.variable)@46:37 compiler.err.non-static.cant.be.ref(-,kindname.method)@50:17 compiler.err.non-static.cant.be.ref(-,kindname.variable)@55:33 compiler.err.non-static.cant.be.ref(-,kindname.variable)@63:37 compiler.err.non-static.cant.be.ref(-,kindname.method)@67:31 compiler.err.non-static.cant.be.ref(-,kindname.method)@76:17
class Fields {
    int n;
    int m() { return n; }
    static int x = n;
//                 ^ J07001 instance-member-in-static-field
    static int y = m();
//                 ^^^ J07001 instance-member-in-static-field
    static {
        Fields.m();
//      ^^^^^^^^^^ J07001 instance-method-through-type-name
        int a = n;
//              ^ J07001 instance-member-in-static-block
        m();
//      ^^^ J07001 instance-member-in-static-block
    }

    void enclosing() {
        class Local {
            int value;
            int get() { return value; }
            static class Nested {
                int read() { return value; }
//                                  ^^^^^ J07001 static-local-type
            }
            static int a = value;
//                         ^^^^^ J07001 static-local-class-member
            static int b = get();
//                         ^^^^^ J07001 static-local-class-member
            static {
                int c = n;
//                      ^ J07001 static-local-class-member
                m();
//              ^^^ J07001 static-local-class-member
            }
            static void run() {
                int d = value;
//                      ^^^^^ J07001 static-local-class-member
                get();
//              ^^^^^ J07001 static-local-class-member
            }
        }
        Object obj = new Object() {
            int count;
            static class Nested {
                int read() { return count; }
//                                  ^^^^^ J07001 static-local-type
            }
            static void run() {
                m();
//              ^^^ J07001 static-anonymous-class-member
            }
        };
        record R() {
            int read() { return n; }
//                              ^ J07001 static-local-type
        }
    }

    static class Nested {
        void enclosing() {
            class Local {
                int read() { return n; }
//                                  ^ J07001 body-class-in-static-nested-class
            }
            Object obj = new Object() {
                void call() { m(); }
//                            ^^^ J07001 body-class-in-static-nested-class
            };
        }
    }
}

interface Values {
    default int get() { return 1; }
    int VALUE = get();
//              ^^^^^ J07001 implicit-static-interface-field
}
