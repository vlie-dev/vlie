//! verdict: javac 27.0.1.1 reject h=92fb723885d612d6 compiler.err.expected@2:14 compiler.err.unexpected.type@2:15 compiler.err.dot.class.expected@2:18
class Foo { @(int) void bar() {} }
         // ^ J01024 parenthesis-after-at
           // ^ J01089
           // ^ J08006 primitive-type-as-a-value
