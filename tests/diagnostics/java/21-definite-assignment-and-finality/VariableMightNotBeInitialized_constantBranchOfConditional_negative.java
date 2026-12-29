//! tests: J21001 assigned-past-constant-branch-of-conditional
//! expect: none
//! verdict: javac 27.0.1.1 accept h=e8b10a27d720b05a
class ConstantBranchOfConditional {
    void run(boolean b) {
        int x;
        if (b ? false : (x = 1) > 0) {
            System.out.println(x);
        }
    }
}
