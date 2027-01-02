// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The bounds a variable starts with (JLS 18.1.3), and approximation.

use vlie_inference_constraints::{Bound, BoundSource, InferencePolicy};
use vlie_inference_constraints_java::JavaPolicy;
use vlie_type_model::{Nullability, Type};

use super::{array, class, of, session, zoo};

#[test]
fn each_declared_bound_but_object_is_an_upper_bound_in_declaration_order() {
    let db = zoo();
    let db = db.db();
    let (sess, [a], [var]) = session(db);
    let object = class(db, "Object");
    let recursive = of(db, "Comparable", &[var]);
    let declared = [
        class(db, "Animal"),
        object,
        recursive,
        object.with_nullability_stripped(db),
        Type::new(db, object.kind(db).clone(), Nullability::Nullable),
    ];
    let var = sess.var(a).expect("declared above");
    assert_eq!(
        JavaPolicy.initial_bounds(db, var, &declared),
        [class(db, "Animal"), recursive]
            .map(|ty| Bound::upper(ty, BoundSource::DeclaredBound))
            .to_vec()
    );
    assert_eq!(JavaPolicy.initial_bounds(db, var, &[]), []);
}

#[test]
fn approximation_leaves_a_resolved_type_as_it_is() {
    let db = zoo();
    let db = db.db();
    let (sess, [a], [var]) = session(db);
    let info = sess.var(a).expect("declared above");
    for t in [class(db, "Dog"), array(db, of(db, "Box", &[var])), var] {
        assert_eq!(JavaPolicy.approximate(db, &sess, info, t), t);
    }
}
