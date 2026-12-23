//! Native clipped arithmetic on independent RGB8 code values.
use nw_domain::projects::effects::ArithmeticOperation;

pub(super) fn options(operation: &ArithmeticOperation, operands_rgb: [u8; 3]) -> String {
    let [red, green, blue] = operands_rgb.map(|operand| expression(operation, operand));
    format!("r='{red}':g='{green}':b='{blue}'")
}

fn expression(operation: &ArithmeticOperation, operand: u8) -> String {
    match operation {
        ArithmeticOperation::And => format!("bitand(val,{operand})"),
        ArithmeticOperation::Or => format!("bitor(val,{operand})"),
        ArithmeticOperation::Xor => format!("bitor(val,{operand})-bitand(val,{operand})"),
        ArithmeticOperation::Add => format!("min(val+{operand},255)"),
        ArithmeticOperation::Subtract => format!("max(val-{operand},0)"),
        ArithmeticOperation::Difference => format!("abs(val-{operand})"),
        ArithmeticOperation::Min => format!("min(val,{operand})"),
        ArithmeticOperation::Max => format!("max(val,{operand})"),
        ArithmeticOperation::BlockAbove => format!("if(gt(val,{operand}),0,val)"),
        ArithmeticOperation::BlockBelow => format!("if(lt(val,{operand}),0,val)"),
        ArithmeticOperation::Slice => format!("if(gte(val,{operand}),255,0)"),
        ArithmeticOperation::Multiply => format!("floor((2*val*{operand}+255)/510)"),
        ArithmeticOperation::Screen => format!("255-floor((2*(255-val)*(255-{operand})+255)/510)"),
    }
}
