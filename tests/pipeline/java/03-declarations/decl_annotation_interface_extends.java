import java.lang.annotation.*;

@interface SimpleAnnotation {
    String value();
}

// Annotation type with type parameters (non-standard but parseable)
@interface GenericAnnotation {
    Class<?> type();
    String[] names() default {};
}
