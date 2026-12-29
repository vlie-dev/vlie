//! verdict: javac 25.0.5 reject h=8e0986bbd014aad2 compiler.err.expected@3:14
class A {
    void foo { int y = 1; }
//           ^ J01022 method-name-without-parameter-list
    int z;
}
