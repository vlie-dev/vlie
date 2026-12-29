//! tests: J08001 array-type-argument-of-a-supertype
//! expect: none
//! verdict: javac 27.0.1.1 accept h=62142c8f105ce5ad
import java.util.ArrayList;

abstract class Builder<T> {
    T start() { return null; }
}

class Booleans extends Builder<boolean[]> {}

class Names extends Builder<String[][]> {}

class Lists extends ArrayList<int[]> {}

class Use {
    static void use(Booleans b, Names n, Lists l) {
        boolean[] flags = b.start();
        String[][] grid = n.start();
        int[] first = l.get(0);
    }
}
