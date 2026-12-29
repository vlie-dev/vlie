//! verdict: javac 27.0.1.1 reject h=b21ecb12f5f0ca3c compiler.err.expected@2:14
class Foo { @++ void bar() {} }
         // ^ J01024 operator-after-at
