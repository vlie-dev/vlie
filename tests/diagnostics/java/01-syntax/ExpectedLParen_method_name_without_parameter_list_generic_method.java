//! verdict: javac 27.0.1.1 reject h=325105967b80eaf5 compiler.err.expected@3:17
class A {
    <T> int foo ;
//              ^ J01022 method-name-without-parameter-list
    int z;
}
