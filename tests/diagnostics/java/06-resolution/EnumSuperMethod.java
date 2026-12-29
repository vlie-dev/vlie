//! from: openjdk-11/TokenType.java
//! tests: J06005 enum-super-method
//! expect: none
//! verdict: javac 27.0.1.1 accept h=27a02baae6c43acd
enum EnumSuperMethod {
    VALUE;
    String label() { return super.name().toLowerCase(); }
}
