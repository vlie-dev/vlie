//! verdict: javac 25.0.5 reject h=4060c83609d240da compiler.err.implicit.class.should.not.have.package.declaration@3:1
// ===== file: tools/Main.java =====
package tools;
//~^ J01095 package-in-a-compact-source-file

void main() {
    System.out.println("hi");
}
