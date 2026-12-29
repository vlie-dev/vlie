//! tests: J20006 colon-group-falls-into-yield
//! expect: none
//! verdict: javac 27.0.1.1 accept h=6685c96f62bddaed
class T {
    String c(int i) {
        return switch (i) {
            case 0:
            default: yield "";
        };
    }
    String d(int i) {
        return switch (i) {
            case 0: System.out.println();
            default: yield "";
        };
    }
}
