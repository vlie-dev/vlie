//! verdict: javac 27.0.1.1 reject h=8607d7cf07496aa0 compiler.err.orphaned@5:9
class Foo {
    void f() {
        int x = 0;
        case 1:
//~^ J01076 groups-read-to-the-closing-brace
        x = 1;
        break;
        default:
        break;
    }
}
