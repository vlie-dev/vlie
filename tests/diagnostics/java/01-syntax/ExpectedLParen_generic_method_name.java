//! verdict: javac 25.0.5 reject h=325105967b80eaf5 compiler.err.expected@3:17
class A {
    <T> int foo ;
//              ^ J01022 method-name-without-parameter-list
    int z;
}
