//! tests: J01100 constructor-after-semicolon
//! expect: none
//! verdict: javac 27.0.1.1 accept h=699f9ed82b8c7d0e
// After the `;` that ends the constants, the enum's own name followed by `(`
// starts a constructor, not a constant.
enum Sizes {
    SMALL(1), LARGE(2);

    private final int weight;

    Sizes(int weight) {
        this.weight = weight;
    }

    int weight() {
        return weight;
    }
}
