//! verdict: javac 27.0.1.1 reject h=9288213471b0cbb1 compiler.err.method.does.not.override.superclass@2:59
class Base { void present() {} } class Sub extends Base { @Override void absent() {} }
                                                       // ^^^^^^^^^ J13012 no-method-of-that-name
