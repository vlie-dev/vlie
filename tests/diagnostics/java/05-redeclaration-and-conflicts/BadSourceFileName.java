//! verdict: javac 27.0.1.1 reject h=bbfbd0c07e4f69e8 compiler.err.bad.file.name@3:1
// ===== file: my-script.java =====
void main() {
//~^ J05010 compact-file-named-by-a-non-identifier
    System.out.println("hi");
}
