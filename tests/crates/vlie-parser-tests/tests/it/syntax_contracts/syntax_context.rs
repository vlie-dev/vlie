// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use vlie_syntax::analysis::FrameStack;

    #[test]
    fn syntax_validator_frame_stack_preserves_root() {
        let mut stack = FrameStack::new(1);
        *stack.current_mut() = 2;
        stack.push(3);
        stack.push(4);
        assert_eq!(
            stack.innermost_first().copied().collect::<Vec<_>>(),
            [4, 3, 2]
        );
        stack.pop();
        assert_eq!(*stack.current(), 3);
        stack.pop();
        stack.pop();
        assert_eq!(*stack.current(), 2);
    }
}
