//! tests: J05010 compact-file-named-by-an-identifier
//! expect: none
//! varies: the name starts with a currency symbol, which starts a Java identifier
//! verdict: javac 27.0.1.1 accept h=21e05cfa7142ca03
// ===== file: €uro.java =====
void main() {
    System.out.println("hi");
}
