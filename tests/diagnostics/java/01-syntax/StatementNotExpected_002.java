//! verdict: javac 27.0.1.1 reject h=753578f8b8cdd34d compiler.err.class.not.allowed@2:35
class T { void f() { while (true) interface I {} } }
                               // ^^^^^^^^^^^^^^ J01075 interface-as-while-body
