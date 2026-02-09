use crate::constants::{
    DEFAULT_REWARD_SPARKS, FREE_DAILY_CAP_SPARKS, MIN_REWARD_ELAPSED_SECS, PRO_DAILY_CAP_SPARKS,
};
use crate::models::{PlanTier, RewardGrant};

#[derive(Debug, Clone)]
pub struct RewardPolicy {
    pub base_sparks: i64,
    pub free_daily_cap: i64,
    pub pro_daily_cap: i64,
    pub min_full_reward_elapsed_secs: i64,
}

impl Default for RewardPolicy {
    fn default() -> Self {
        Self {
            base_sparks: DEFAULT_REWARD_SPARKS,
            free_daily_cap: FREE_DAILY_CAP_SPARKS,
            pro_daily_cap: PRO_DAILY_CAP_SPARKS,
            min_full_reward_elapsed_secs: MIN_REWARD_ELAPSED_SECS,
        }
    }
}

#[derive(Debug, Clone)]
pub struct RewardDecisionContext {
    pub plan: PlanTier,
    pub elapsed_since_state_change_secs: i64,
    pub sparks_earned_today: i64,
    pub recent_completions_this_session: usize,
}

pub fn decide_reward(policy: &RewardPolicy, ctx: &RewardDecisionContext) -> RewardGrant {
    let cap = match ctx.plan {
        PlanTier::Free => policy.free_daily_cap,
        PlanTier::Pro => policy.pro_daily_cap,
    };

    if ctx.sparks_earned_today >= cap {
        return RewardGrant {
            granted: false,
            sparks: 0,
            reason: "daily cap reached".to_string(),
        };
    }

    let mut reward = policy.base_sparks;

    if ctx.elapsed_since_state_change_secs < policy.min_full_reward_elapsed_secs {
        reward = reward.max(2) / 2;
    }

    if ctx.recent_completions_this_session >= 5 {
        reward = reward.max(2) / 2;
    }

    let remaining = cap - ctx.sparks_earned_today;
    reward = reward.min(remaining);

    if reward <= 0 {
        return RewardGrant {
            granted: false,
            sparks: 0,
            reason: "no reward budget left".to_string(),
        };
    }

    RewardGrant {
        granted: true,
        sparks: reward,
        reason: "verified turn completion".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decays_reward_for_micro_turns() {
        let policy = RewardPolicy::default();
        let ctx = RewardDecisionContext {
            plan: PlanTier::Free,
            elapsed_since_state_change_secs: 2,
            sparks_earned_today: 0,
            recent_completions_this_session: 0,
        };

        let reward = decide_reward(&policy, &ctx);
        assert!(reward.granted);
        assert_eq!(reward.sparks, policy.base_sparks / 2);
    }

    #[test]
    fn respects_daily_cap() {
        let policy = RewardPolicy::default();
        let ctx = RewardDecisionContext {
            plan: PlanTier::Free,
            elapsed_since_state_change_secs: 10,
            sparks_earned_today: policy.free_daily_cap,
            recent_completions_this_session: 0,
        };

        let reward = decide_reward(&policy, &ctx);
        assert!(!reward.granted);
    }
}
