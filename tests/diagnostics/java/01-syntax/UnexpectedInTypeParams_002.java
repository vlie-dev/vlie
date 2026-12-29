//! verdict: javac 27.0.1.1 reject h=ef627b777bf3c1cb compiler.err.expected@2:12 compiler.err.class.method.or.field.expected@2:17
class Foo<T @Bar> {}
         // ^ J01040 annotation-after-name
