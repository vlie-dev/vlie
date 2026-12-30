//! tests: J11003 unbounded-wildcard-takes-declared-bound
//! expect: none
//! verdict: javac 27.0.1.1 accept h=1fc3ccad5b285314
import java.util.List;

interface Description {}

interface Filterable<T, S extends Filterable<T, S>> extends List<T> {}

interface Parameters<T extends Description> extends Filterable<T, Parameters<T>> {}

class Substituting {
    Substituting(Object owner, List<? extends Description> parameters) {}

    static Substituting of(Parameters<?> parameters) {
        return new Substituting(null, parameters);
    }
}
