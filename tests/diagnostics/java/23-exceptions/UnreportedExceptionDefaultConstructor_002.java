//! verdict: javac 25.0.5 reject h=27f1f1d8dc6bd542 compiler.err.unreported.exception.default.constructor@3:1
class Super { Super() throws java.io.IOException {} }
class Derived extends Super {}
//~^ J23002 superclass-ctor-throws-checked
