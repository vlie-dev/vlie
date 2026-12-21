class CaptureKeepsTypeVariable {
    interface Node {}

    interface Stream<T extends Node> {
        T head();
    }

    <B> B first(Stream<? extends B> upstream) {
        var head = upstream.head();
        return head;
    }

    <B extends Node> B firstWithNarrowerBound(Stream<? extends B> upstream) {
        var head = upstream.head();
        return head;
    }
}
