//! expect: none
//! verdict: javac 27.0.1.1 accept h=a0e952a0a3f4ff80
class AssignedInFinallyAfterLabeledBreak {
    int value(boolean first, boolean second) {
        final int result;
        done: {
            try {
                do {
                    if (first && second) break done;
                } while (false);
            } finally {
                result = 1;
            }
        }
        return result;
    }
}
