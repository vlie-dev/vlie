//! expect: none
//! verdict: javac 27.0.1.1 accept h=6b6174922afa7344
class AssignedAcrossFinallyJumpTargets {
    void breakPastLoop(boolean repeat) {
        final int y;
        for (;;) {
            try {
                while (repeat) {
                    y = 1;
                    return;
                }
                y = 2;
            } finally {
                break;
            }
        }
    }

    void breakPastSwitch(int value) {
        final int y;
        for (;;) {
            try {
                switch (value) {
                    case 0 -> {
                        y = 1;
                        return;
                    }
                }
                y = 2;
            } finally {
                break;
            }
        }
    }

    void continuePastLoop(boolean repeat) {
        for (;;) {
            final int y;
            try {
                while (repeat) {
                    y = 1;
                    return;
                }
                y = 2;
            } finally {
                continue;
            }
        }
    }
}
