//! tests: J05010 compact-file-named-by-a-keyword
//! verdict: javac 27.0.1.1 reject h=cd021711cb77faaa compiler.err.bad.file.name@4:1
// ===== file: switch.java =====
void main() {
//~^ J05010 compact-file-named-by-a-keyword
    System.out.println("hi");
}
