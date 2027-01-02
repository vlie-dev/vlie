//! verdict: javac 27.0.1.1 reject h=c0839ad82c615a6c compiler.err.implicit.class.does.not.have.main.method@2:1
class String {}
//~^ J14025 main-of-the-wrong-shape
void main(String[] args) {}
