@interface MyAnnotation {
    String value() default "";
    int priority() default 0;
    Class<?> type() default Object.class;
}
