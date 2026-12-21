//! verdict: javac 25.0.5 reject h=0094e840d2da687e compiler.err.expected@2:11 compiler.err.class.method.or.field.expected@2:20
class Foo<double @B> { }
              // ^ J01040 annotation-after-primitive
