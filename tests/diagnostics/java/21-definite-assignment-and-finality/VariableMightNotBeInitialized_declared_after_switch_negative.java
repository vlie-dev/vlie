//! tests: J21001 declared-after-switch-block-local
//! expect: none
//! verdict: javac 27.0.1.1 accept h=9896e04576ca655a
// JLS 6.3: a local of a switch block ends with the block, so the `act` after
// it is another variable. `both` is assigned on each path.
class T {
    int after(int id) {
        switch (id) {
            case 1:
                int act = 5;
                return act;
            default:
                break;
        }
        int act = 7;
        return act;
    }

    int both(boolean first) {
        int both;
        if (first) {
            both = 1;
        } else {
            both = 2;
        }
        return both;
    }
}
