//! verdict: javac 25.0.5 reject h=b4033c7706292ea6 compiler.err.unreported.exception.default.constructor@4:1
class Chk extends java.lang.Exception {}
class Parent { Parent() throws Chk {} }
class Child extends Parent {}
//~^ J23002 superclass-ctor-throws-checked
