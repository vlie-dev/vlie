//! tests: J29004 initializer-of-the-declared-type
//! xlint: -XDfind=local
//! verdict: javac 27.0.1.1 accept h=46cfd151e84c1b4d compiler.warn.local.redundant.type@6:16 compiler.warn.local.redundant.type@8:13
class Locals {
    void run(int count) {
        String name = "";
//~^ J29004 initializer-of-the-declared-type
        int next = count + 1;
//~^ J29004 initializer-of-the-declared-type
    }
}
