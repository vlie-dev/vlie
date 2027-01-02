//! tests: J29005 local-functional-interface
//! tests: J29005 inherited-local-functional-interface
//! xlint: -XDfind=lambda
//! verdict: javac 27.0.1.1 accept h=f2ebdf7a5358bbb7 compiler.warn.potential.lambda.found@9:31 compiler.warn.potential.lambda.found@11:31
class Host {
    void f() {
        interface Local { void run(); }
        interface Child extends Local { boolean equals(Object other); }
        Local a = new Local() { public void run() {} };
//~^ J29005 local-functional-interface
        Child b = new Child() { public void run() {} };
//~^ J29005 inherited-local-functional-interface
    }
}
