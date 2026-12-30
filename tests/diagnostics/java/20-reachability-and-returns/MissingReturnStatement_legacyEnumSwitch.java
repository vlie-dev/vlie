//! verdict: javac 27.0.1.1 reject h=5da238862c1ebf4f compiler.err.missing.ret.stmt@10:5
class S {
    enum Color { RED, GREEN }

    int legacyEnum(Color c) {
        switch (c) {
            case RED -> { return 1; }
            case GREEN -> { return 2; }
        }
    }
//  ^ J20003 legacy-enum-switch
}
