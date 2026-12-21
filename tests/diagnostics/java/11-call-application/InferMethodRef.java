//! expect: none
//! verdict: javac 25.0.5 accept h=e21481ffe6d84a72
package test;

interface Greeter {
    String greet(String name);
}

class MethodRef {
    String hello(String name) {
        return name;
    }

    void m() {
        Greeter g = this::hello;
    }
}
