//! release: 15
//! verdict: javac 25.0.5 reject h=d1ee91e2172a7b8e compiler.err.intf.not.allowed.here@5:9
class Locals {
    void local() {
        interface Shape { }
//~^ J27014 local-interface-below-release-16
    }
}
