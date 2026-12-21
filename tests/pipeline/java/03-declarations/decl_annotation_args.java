import java.lang.annotation.*;
@Target({ElementType.METHOD, ElementType.TYPE})
@interface Multi {}

@interface Named {
    String name() default "anon";
    String address() default "here";
}
@Named(name = "fred", address = "there")
class AnnotationArgs {}
