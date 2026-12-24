//! expect: none
//! verdict: javac 25.0.5 accept h=a0e952a0a3f4ff80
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
