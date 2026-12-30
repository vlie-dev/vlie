//! tests: J08001 raw-field-access
//! expect: none
//! verdict: javac 27.0.1.1 accept h=8fb407e56734adfe
interface Start<N> {
    Start<java.util.List<?>> LIST = null;
}

class Settings<T> {
    static final Start<java.util.List<?>> FIRST = Start.LIST;

    static <N> N parse(Start<N> start) {
        return null;
    }

    static int size() {
        return parse(Start.LIST).size();
    }

    protected Class<T> type;

    Settings() {}

    @SuppressWarnings({"unchecked", "rawtypes"})
    Settings(Settings copy) {
        this.type = copy.type;
    }
}
