class AnnotatedExpressionLocations {
    interface Factory {
        AnnotatedExpressionLocations make();
    }

    Object cast(Object[] values) {
        return (@A Object) values[0];
    }

    Factory ctor() {
        return @A AnnotatedExpressionLocations::new;
    }

    Factory ternary(boolean flag) {
        return flag ? @A AnnotatedExpressionLocations::new : @B AnnotatedExpressionLocations::new;
    }
}

@java.lang.annotation.Target(java.lang.annotation.ElementType.TYPE_USE)
@interface A { }
@java.lang.annotation.Target(java.lang.annotation.ElementType.TYPE_USE)
@interface B { }
