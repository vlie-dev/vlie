//! tests: J19007 group-ends-abruptly
//! expect: none
//! xlint: fallthrough
//! verdict: javac 27.0.1.1 accept h=9e643142822a4757
class Steps {
    int run(int x) {
        switch (x) {
            case 1:
                return 1;
            case 2:
                if (x > 0) {
                    break;
                } else {
                    throw new IllegalStateException();
                }
            case 3:
            case 4:
                while (true) {
                    x++;
                }
            case 5:
                try {
                    return 2;
                } finally {
                    x++;
                }
            default:
                x--;
        }
        switch (x) {
            case 1 -> x++;
            case 2 -> x--;
            default -> {}
        }
        return x;
    }
}
