import java.lang.annotation.ElementType;
import java.lang.annotation.Target;
import java.util.List;

@Target(ElementType.TYPE_USE)
@interface Nullable {}

class F { List<@Nullable Boolean> f; }
