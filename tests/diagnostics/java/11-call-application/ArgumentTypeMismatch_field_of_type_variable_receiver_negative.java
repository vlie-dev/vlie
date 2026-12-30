//! tests: J11003 field-of-type-variable-receiver
//! expect: none
//! verdict: javac 27.0.1.1 accept h=9a9aa682bffb6f00
import java.time.Instant;

// spring's `EntityPredicate<E extends Entity>`: a field read through a
// receiver of a type variable is its bound's field (JLS 4.4, 4.9), so
// `entity.createdDate` is an `Instant`, and so is a field the bound inherits.
class Base {
    Instant updatedDate;
}

class Entity extends Base {
    Instant createdDate;
}

abstract class EntityPredicate<E extends Entity> {
    Instant createdBefore;

    boolean accept(E entity) {
        return createdBefore == null
                || createdBefore.compareTo(entity.createdDate) >= 0
                || createdBefore.compareTo(entity.updatedDate) >= 0;
    }
}
