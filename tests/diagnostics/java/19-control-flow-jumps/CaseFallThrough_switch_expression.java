//! tests: J19007 group-of-a-switch-expression
//! expect: none
//! xlint: fallthrough
//! verdict: javac 25.0.5 accept h=be0c749be9bbd307
class Yields {
    int run(int x) {
        return switch (x) {
            case 1:
                x++;
            case 2:
                x--;
            case 3:
                yield x;
            default:
                yield 0;
        };
    }
}
