import java.io.Serializable;

class C {
    <T extends Serializable & Comparable<T>> void v() {}
}
