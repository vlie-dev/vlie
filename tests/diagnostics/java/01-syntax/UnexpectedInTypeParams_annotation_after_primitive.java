//! verdict: javac 27.0.1.1 reject h=8d61baf9ea6ed588 compiler.err.expected@2:11 compiler.err.class.method.or.field.expected@2:24
class Foo<int @Annotate> { }
           // ^ J01040 annotation-after-primitive
