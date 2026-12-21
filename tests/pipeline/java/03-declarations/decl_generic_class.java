// ===== file: GenericClass.java =====
import java.io.Serializable;

public class GenericClass<T extends Comparable<T>> implements Serializable {
    private final T value;

    public GenericClass(T value) {
        this.value = value;
    }

    public T getValue() {
        return value;
    }
}
