//! tests: J13008 implemented-through-class-files
//! expect: none
//! verdict: javac 27.0.1.1 accept h=56c4e73f2a0918a3
import java.util.AbstractList;
import java.util.function.BinaryOperator;
import java.util.function.UnaryOperator;

class Upper implements UnaryOperator<String> {
    public String apply(String text) {
        return text.toUpperCase();
    }
}

class Joiner implements BinaryOperator<String> {
    public String apply(String left, String right) {
        return left + right;
    }
}

class Digits extends AbstractList<Integer> {
    public Integer get(int index) {
        return index;
    }

    public int size() {
        return 10;
    }
}

class Matrix implements UnaryOperator<int[]> {
    public int[] apply(int[] row) {
        return row;
    }
}
