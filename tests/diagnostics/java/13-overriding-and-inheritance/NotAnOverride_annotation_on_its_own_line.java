//! tests: J13012 annotation-on-its-own-line
//! verdict: javac 27.0.1.1 reject h=2982bdfc7b8ba41c compiler.err.method.does.not.override.superclass@6:5
class Base {}

class Derived extends Base {
    @Override
//  ^^^^^^^^^ J13012 annotation-on-its-own-line
    void invented() {}
}
