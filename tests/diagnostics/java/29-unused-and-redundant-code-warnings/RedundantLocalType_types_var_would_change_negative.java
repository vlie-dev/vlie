//! release: 25
//! tests: J29004 types-var-would-change
//! expect: none
//! xlint: -XDfind=local
//! verdict: javac 25.0.5 accept h=6b51504bb801bc8a
class Locals {
    void run() {
        Object widened = "";
        long longer = 0;
        var inferred = 1;
        String absent = null;
        Runnable task = () -> { };
    }
}
