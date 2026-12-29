//! verdict: javac 27.0.1.1 reject h=f87551a325dd8eae compiler.err.no.intf.expected.here@5:21
interface Shape {
    int area();
}
class Child extends Shape {} //~ J14030 interface-in-extends
