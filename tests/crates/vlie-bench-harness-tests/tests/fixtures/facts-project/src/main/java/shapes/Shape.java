package shapes;

/** A plane figure, implemented by {@link Circle} and {@link Square}. */
public interface Shape {
    /** The enclosed area. */
    double area();

    /**
     * Scales the figure.
     *
     * @param factor the scale factor
     * @return the scaled figure
     */
    Shape scaled(double factor);
}
