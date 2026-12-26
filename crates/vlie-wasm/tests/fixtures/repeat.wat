;; SPDX-FileCopyrightText: 2026 Vlie Development Team
;; SPDX-License-Identifier: Apache-2.0
(component
  (core module $module
    (global $counter (mut i32) (i32.const 0))
    (func (export "count") (param i32) (result i32)
      global.get $counter
      local.get 0
      i32.add
      global.set $counter
      global.get $counter))
  (core instance $instance (instantiate $module))
  (func (export "count") (param "input" u32) (result u32)
    (canon lift (core func $instance "count"))))
