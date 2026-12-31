//! expect: none
//! verdict: javac 27.0.1.1 accept h=29f47baaf55ff411
import java.util.List;

interface Node {
    void onlyOuter();
}

class Graph<N extends Node> {
    static class Node {}

    void check(N n) {
        n.onlyOuter();
    }

    void rawSam(List<String> strings) {
        Iterable it = () -> strings.iterator();
    }
}
