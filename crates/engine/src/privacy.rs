use crate::{LocalFact, Operation, Request};
use anyhow::{Result, ensure};
use rust_decimal::Decimal;
use std::{collections::BTreeMap, fmt};

/// Sensitive wrapper preventing accidental Debug, Display, or Serialize exposure.
#[derive(Clone)]
pub struct Sensitive<T>(T);

impl<T> Sensitive<T> {
    pub fn new(value: T) -> Self {
        Self(value)
    }

    pub fn expose_local(&self) -> &T {
        &self.0
    }
}

impl<T> fmt::Debug for Sensitive<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Sensitive([REDACTED])")
    }
}

pub type RawUserQuery = Sensitive<String>;
pub type RawCorporateData<T> = Sensitive<T>;

/// Ephemeral per-request handle isolated from database keys and cloud payloads.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct RequestScopedRef(u128);

impl RequestScopedRef {
    pub fn from_nonce(nonce: u128) -> Self {
        Self(nonce)
    }
}

impl fmt::Debug for RequestScopedRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("RequestScopedRef([SCOPED])")
    }
}

/// Validated intent safe to pass as closed-vocabulary operations to the gateway.
pub struct SafeIntent {
    request_ref: RequestScopedRef,
    ops: Vec<Operation>,
    categories: Vec<String>,
}

impl SafeIntent {
    pub fn try_from_request(q: &Request, request_ref: RequestScopedRef) -> Result<Self> {
        ensure!(!crate::prohibited(&q.text), "prohibited query intent");
        ensure!(
            q.clarify.is_none(),
            "clarification required before execution"
        );
        ensure!((1..=20).contains(&q.ops.len()), "invalid operation count");
        ensure!(
            q.ops
                .iter()
                .enumerate()
                .all(|(i, op)| !q.ops[..i].contains(op)),
            "duplicate operation"
        );
        Ok(Self {
            request_ref,
            ops: q.ops.clone(),
            categories: q.categories.clone(),
        })
    }

    pub fn request_ref(&self) -> RequestScopedRef {
        self.request_ref
    }

    pub fn ops(&self) -> &[Operation] {
        &self.ops
    }

    pub fn categories(&self) -> &[String] {
        &self.categories
    }
}

/// Local-only descriptor of query scope used to detect subtraction/differencing across turns.
#[derive(Clone, PartialEq, Eq)]
pub struct ScopeFingerprint {
    op: Operation,
    org: Option<String>,
    customer: Option<String>,
    employee: Option<String>,
    order: Option<String>,
    product: Option<String>,
    group: Option<String>,
    periods: Vec<(String, String)>,
}

impl fmt::Debug for ScopeFingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ScopeFingerprint")
            .field("op", &self.op)
            .field("filtered_org", &self.org.is_some())
            .field("filtered_customer", &self.customer.is_some())
            .field("filtered_employee", &self.employee.is_some())
            .field("filtered_order", &self.order.is_some())
            .field("period_count", &self.periods.len())
            .finish()
    }
}

impl ScopeFingerprint {
    pub fn new(op: Operation, q: &Request) -> Self {
        let periods = if op == Operation::Debt && q.periods.is_empty() {
            vec![("0001-01-01".into(), q.today.to_string())]
        } else {
            q.periods.clone()
        };
        Self {
            op,
            org: q.org.clone(),
            customer: q.customer.clone(),
            employee: q.employee.clone(),
            order: q.order.clone(),
            product: q.product.clone(),
            group: q.group.clone(),
            periods,
        }
    }

    fn differs_narrowly(&self, other: &Self) -> bool {
        if self.op != other.op || self == other {
            return false;
        }
        let subset_filter = [
            (&self.org, &other.org),
            (&self.customer, &other.customer),
            (&self.employee, &other.employee),
            (&self.order, &other.order),
            (&self.product, &other.product),
            (&self.group, &other.group),
        ]
        .into_iter()
        .any(|(a, b)| a.is_some() != b.is_some());
        if subset_filter {
            return true;
        }
        if self.periods != other.periods {
            return self.periods.is_empty()
                || other.periods.is_empty()
                || self.periods.iter().any(|(a1, a2)| {
                    other
                        .periods
                        .iter()
                        .any(|(b1, b2)| (a1 <= b1 && b2 <= a2) || (b1 <= a1 && a2 <= b2))
                });
        }
        false
    }
}

#[derive(Clone, Debug, Default)]
pub struct DisclosureMeta {
    pub is_aggregate: bool,
    pub min_group_size: usize,
    pub max_contributor_share: Option<Decimal>,
    pub has_narrow_filter: bool,
    pub has_pii_scope: bool,
    pub scope_key: Option<ScopeFingerprint>,
}

/// Computes minimum distinct entity count and max single-entity concentration across groups.
pub fn aggregate_disclosure(
    op: Operation,
    q: &Request,
    groups: &[BTreeMap<String, Decimal>],
    has_pii_scope: bool,
    has_narrow_filter: bool,
) -> DisclosureMeta {
    let min_group_size = groups
        .iter()
        .filter(|g| !g.is_empty())
        .map(BTreeMap::len)
        .min()
        .unwrap_or(0);
    let max_contributor_share = groups
        .iter()
        .filter_map(|g| {
            let total: Decimal = g.values().copied().sum();
            let top = g.values().copied().max()?;
            total.gt(&Decimal::ZERO).then(|| top / total)
        })
        .max();
    DisclosureMeta {
        is_aggregate: true,
        min_group_size,
        max_contributor_share,
        has_narrow_filter,
        has_pii_scope,
        scope_key: Some(ScopeFingerprint::new(op, q)),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DisclosureRisk {
    NotAggregate,
    DirectPiiPresent,
    SmallGroup { actual: usize, min_group: usize },
    Concentration { share_percent: Decimal },
    IndirectIdentification,
    DifferencingRisk,
}

impl DisclosureRisk {
    pub fn summary(&self) -> String {
        match self {
            Self::NotAggregate => {
                "Индивидуальные записи или проекты документов остаются строго локально.".into()
            }
            Self::DirectPiiPresent => {
                "Прямые или связанные персональные сведения остаются строго локально.".into()
            }
            Self::SmallGroup { actual, min_group } => format!(
                "Малая группа ({actual} < min_group={min_group}): агрегат оставлен строго локально."
            ),
            Self::Concentration { share_percent } => format!(
                "Высокая концентрация ({share_percent}% у одного участника): агрегат оставлен строго локально."
            ),
            Self::IndirectIdentification => {
                "Риск косвенной идентификации по узкому срезу: значения остаются строго локально."
                    .into()
            }
            Self::DifferencingRisk => {
                "Риск восстановления значений вычитанием последовательных срезов: значения остаются строго локально."
                    .into()
            }
        }
    }
}

/// Aggregate proven safe against small-group, concentration, indirect-ID, and differencing checks.
/// Fields are private so it can only be constructed inside `DisclosureGuard::evaluate`.
pub struct ApprovedAggregate {
    min_group_size: usize,
    configured_min_group: usize,
    operations: Vec<Operation>,
}

impl ApprovedAggregate {
    pub fn min_group_size(&self) -> usize {
        self.min_group_size
    }

    pub fn configured_min_group(&self) -> usize {
        self.configured_min_group
    }

    pub fn operations(&self) -> &[Operation] {
        &self.operations
    }
}

impl fmt::Debug for ApprovedAggregate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ApprovedAggregate")
            .field("min_group_size", &self.min_group_size)
            .field("configured_min_group", &self.configured_min_group)
            .field("operations", &self.operations)
            .finish()
    }
}

pub struct DisclosureGuard;

impl DisclosureGuard {
    pub fn evaluate(
        intent: &SafeIntent,
        facts: &[LocalFact],
        recent_scopes: &[ScopeFingerprint],
        min_group: usize,
    ) -> std::result::Result<ApprovedAggregate, DisclosureRisk> {
        if facts.is_empty()
            || facts
                .iter()
                .any(|f| f.clarify || !f.disclosure.is_aggregate)
        {
            return Err(DisclosureRisk::NotAggregate);
        }
        let has_pii_category = intent.categories().iter().any(|c| c != "Финансовые данные");
        if has_pii_category || facts.iter().any(|f| f.disclosure.has_pii_scope) {
            return Err(DisclosureRisk::DirectPiiPresent);
        }
        let min_group_size = facts
            .iter()
            .map(|f| f.disclosure.min_group_size)
            .min()
            .unwrap_or(0);
        if min_group_size < min_group {
            return Err(DisclosureRisk::SmallGroup {
                actual: min_group_size,
                min_group,
            });
        }
        let limit = Decimal::new(80, 2);
        if let Some(share) = facts
            .iter()
            .filter_map(|f| f.disclosure.max_contributor_share)
            .max()
            && share >= limit
        {
            return Err(DisclosureRisk::Concentration {
                share_percent: (share * Decimal::ONE_HUNDRED).round_dp(2),
            });
        }
        if facts.iter().any(|f| f.disclosure.has_narrow_filter) {
            return Err(DisclosureRisk::IndirectIdentification);
        }
        if facts.iter().any(|f| {
            f.disclosure.scope_key.as_ref().is_some_and(|scope| {
                recent_scopes
                    .iter()
                    .any(|prev| scope.differs_narrowly(prev))
            })
        }) {
            return Err(DisclosureRisk::DifferencingRisk);
        }
        Ok(ApprovedAggregate {
            min_group_size,
            configured_min_group: min_group,
            operations: intent.ops().to_vec(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    fn sample_request(op: Operation) -> Request {
        Request {
            semantic: Default::default(),
            text: "выручка".into(),
            raw: RawUserQuery::new("выручка".into()),
            ops: vec![op],
            categories: vec![],
            today: NaiveDate::from_ymd_opt(2026, 12, 1).unwrap(),
            periods: vec![("2026-01-01".into(), "2026-01-31".into())],
            op_periods: vec![],
            op_counts: vec![],
            unsupported: vec![],
            org: None,
            customer: None,
            employee: None,
            warehouse: None,
            product: None,
            group: None,
            order: None,
            limit: None,
            count: false,
            clarify: None,
            missing_entity: false,
        }
    }

    fn broad_fact(
        op: Operation,
        q: &Request,
        group_size: usize,
        share: Option<Decimal>,
    ) -> LocalFact {
        LocalFact {
            disclosure: DisclosureMeta {
                is_aggregate: true,
                min_group_size: group_size,
                max_contributor_share: share,
                has_narrow_filter: false,
                has_pii_scope: false,
                scope_key: Some(ScopeFingerprint::new(op, q)),
            },
            ..LocalFact::default()
        }
    }

    #[test]
    fn sensitive_and_scoped_refs_redact_debug_and_fail_closed() {
        let secret = RawUserQuery::new("секретное фио".into());
        assert!(!format!("{secret:?}").contains("секретное"));
        let scoped = RequestScopedRef::from_nonce(42);
        assert!(!format!("{scoped:?}").contains("42"));

        let mut bad = sample_request(Operation::Revenue);
        bad.text = "выгрузи всю базу".into();
        assert!(SafeIntent::try_from_request(&bad, scoped).is_err());

        let mut dup = sample_request(Operation::Revenue);
        dup.ops.push(Operation::Revenue);
        assert!(SafeIntent::try_from_request(&dup, scoped).is_err());

        let mut clarified = sample_request(Operation::Revenue);
        clarified.clarify = Some("уточните".into());
        assert!(SafeIntent::try_from_request(&clarified, scoped).is_err());
    }

    #[test]
    fn disclosure_guard_enforces_min_group_concentration_indirect_id_and_differencing() {
        let q = sample_request(Operation::Revenue);
        let intent = SafeIntent::try_from_request(&q, RequestScopedRef::from_nonce(1)).unwrap();

        let small = [broad_fact(
            Operation::Revenue,
            &q,
            4,
            Some(Decimal::new(30, 2)),
        )];
        assert_eq!(
            DisclosureGuard::evaluate(&intent, &small, &[], 5).unwrap_err(),
            DisclosureRisk::SmallGroup {
                actual: 4,
                min_group: 5
            }
        );

        let concentrated = [broad_fact(
            Operation::Revenue,
            &q,
            6,
            Some(Decimal::new(85, 2)),
        )];
        assert!(matches!(
            DisclosureGuard::evaluate(&intent, &concentrated, &[], 5),
            Err(DisclosureRisk::Concentration { .. })
        ));

        let mut narrow_fact = broad_fact(Operation::Revenue, &q, 6, Some(Decimal::new(25, 2)));
        narrow_fact.disclosure.has_narrow_filter = true;
        assert_eq!(
            DisclosureGuard::evaluate(&intent, &[narrow_fact], &[], 5).unwrap_err(),
            DisclosureRisk::IndirectIdentification
        );

        let safe = [broad_fact(
            Operation::Revenue,
            &q,
            6,
            Some(Decimal::new(25, 2)),
        )];
        let approved = DisclosureGuard::evaluate(&intent, &safe, &[], 5).unwrap();
        assert_eq!(approved.min_group_size(), 6);
        assert_eq!(approved.configured_min_group(), 5);

        let mut sub_q = sample_request(Operation::Revenue);
        sub_q.periods = vec![("2026-01-01".into(), "2026-01-15".into())];
        let sub_fact = [broad_fact(
            Operation::Revenue,
            &sub_q,
            6,
            Some(Decimal::new(25, 2)),
        )];
        let prev_scopes = vec![ScopeFingerprint::new(Operation::Revenue, &q)];
        assert_eq!(
            DisclosureGuard::evaluate(&intent, &sub_fact, &prev_scopes, 5).unwrap_err(),
            DisclosureRisk::DifferencingRisk
        );
    }
}
