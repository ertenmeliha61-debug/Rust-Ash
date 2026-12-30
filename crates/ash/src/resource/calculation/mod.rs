//! Calculations: values derived from a record.

pub mod builtins;

use crate::context::CalculationContext;
use crate::expr::{FunctionExpr, TemplateOpts, fill_template};
use crate::load::LoadStatement;
use crate::{Atom, Expr, Keyword, Query, Record, Result, TypeRef, Value, atom};
use std::sync::Arc;

/// Computes a value for records, in memory with [`Calculation::calculate`], with an expression that
/// a data layer can run, or both. Options are the fields of the implementing struct.
///
/// Put [`#[callbacks]`](macro@crate::callbacks) on implementations that define `expression`, or that
/// do not define `calculate`, so that Ash knows about it.
#[allow(unused_variables)]
pub trait Calculation: Send + Sync + 'static {
    fn name(&self) -> Atom {
        Atom::new(std::any::type_name::<Self>())
    }
    fn opts(&self) -> Keyword {
        Keyword::new()
    }
    fn init(&self) -> Result<()> {
        Ok(())
    }
    fn describe(&self) -> String {
        format!("#{}<{:?}>", self.name(), self.opts())
    }
    /// One value per record, in the same order. `Ok(None)` means that the value can not be
    /// computed in memory (`:unknown`).
    fn calculate(
        &self,
        records: &[Record],
        context: &CalculationContext,
    ) -> Result<Option<Vec<Value>>> {
        Ok(None)
    }
    fn has_calculate(&self) -> bool {
        true
    }
    fn expression(&self, context: &CalculationContext) -> Expr {
        Expr::Value(Value::Nil)
    }
    fn has_expression(&self) -> bool {
        false
    }
    /// What has to be loaded on the records for `calculate`.
    fn load(&self, query: &Query, context: &CalculationContext) -> LoadStatement {
        LoadStatement::default()
    }
    /// Whether relationships loaded by `load` only select the fields that were asked for.
    fn strict_loads(&self) -> bool {
        true
    }
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        None
    }
}

/// The expression of a calculation with its arguments filled in. The actor, tenant and context are
/// not always known when an expression is built, so filling those is up to the caller.
pub fn expression(module: &dyn Calculation, context: &CalculationContext) -> Expr {
    let expr = module.expression(context);
    if context.arguments.is_empty() {
        return expr;
    }
    let opts = TemplateOpts { args: Some(&context.arguments), ..Default::default() };
    fill_template(&expr, &opts).unwrap_or(expr)
}

/// `type(expr, type, constraints)`. Set `casted` when a literal is known to have the type already.
pub(crate) fn type_expr(expr: Expr, type_: &TypeRef, constraints: &Keyword, casted: bool) -> Expr {
    let name = atom!("type");
    let args = vec![expr, Value::from(type_).into(), Value::from(constraints).into()];
    match crate::expr::function::builtin(&name) {
        Some(func) => {
            let mut call = FunctionExpr::new(func, args);
            if casted {
                call.extra.put(atom!("casted?"), true);
            }
            Expr::Function(Arc::new(call))
        }
        None => Expr::call(name, args),
    }
}

/// Conversion into a calculation: any [`Calculation`], or an expression.
pub trait IntoCalculation {
    fn into_calculation(self) -> Arc<dyn Calculation>;
}
impl<T: Calculation> IntoCalculation for T {
    fn into_calculation(self) -> Arc<dyn Calculation> {
        Arc::new(self)
    }
}
impl IntoCalculation for Arc<dyn Calculation> {
    fn into_calculation(self) -> Arc<dyn Calculation> {
        self
    }
}
impl IntoCalculation for Expr {
    fn into_calculation(self) -> Arc<dyn Calculation> {
        Arc::new(builtins::Expression { expr: self })
    }
}

/// The calculation made from an inline function. Create one with [`calculation_fn`].
pub struct FunctionCalculation<F>(pub F);
impl<F> Calculation for FunctionCalculation<F>
where
    F: Fn(&[Record], &CalculationContext) -> Result<Vec<Value>> + Send + Sync + 'static,
{
    fn name(&self) -> Atom {
        Atom::new("Ash.Resource.Calculation.Function")
    }
    fn calculate(
        &self,
        records: &[Record],
        context: &CalculationContext,
    ) -> Result<Option<Vec<Value>>> {
        (self.0)(records, context).map(Some)
    }
}
/// Makes a calculation from a function of all records.
pub fn calculation_fn<F>(f: F) -> Arc<dyn Calculation>
where
    F: Fn(&[Record], &CalculationContext) -> Result<Vec<Value>> + Send + Sync + 'static,
{
    Arc::new(FunctionCalculation(f))
}
/// Makes a calculation from a function of a single record.
pub fn calculation_each<F>(f: F) -> Arc<dyn Calculation>
where
    F: Fn(&Record, &CalculationContext) -> Result<Value> + Send + Sync + 'static,
{
    calculation_fn(move |records, context| records.iter().map(|r| f(r, context)).collect())
}
