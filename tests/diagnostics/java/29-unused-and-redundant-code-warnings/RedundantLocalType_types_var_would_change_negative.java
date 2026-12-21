//! tests: J29004 types-var-would-change
//! expect: none
//! xlint: -XDfind=local
//! verdict: javac 25.0.5 accept h=5ec5ac1cb2ae6be5
class Locals {
    void run() {
        Object widened = "";
        long longer = 0;
        var inferred = 1;
        String absent = null;
        Runnable task = () -> { };
    }
}
