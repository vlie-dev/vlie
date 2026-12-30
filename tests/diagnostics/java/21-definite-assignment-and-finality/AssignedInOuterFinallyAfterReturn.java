//! expect: none
//! verdict: javac 27.0.1.1 accept h=1b491425c3fa7828
class AssignedInOuterFinallyAfterReturn {
    final int result;

    AssignedInOuterFinallyAfterReturn() {
        try {
            try {
                return;
            } finally {
                return;
            }
        } finally {
            result = 1;
        }
    }
}
