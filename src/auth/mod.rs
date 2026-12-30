use crate::UserId;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Member,
    Maintainer,
    Owner,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Chat,
    ManageCredentials,
    RunIssue,
    ApproveMerge,
}
pub struct Session {
    pub user: UserId,
    pub expires: u64,
    pub revoked: bool,
    pub role: Role,
}
impl Session {
    // Run only after JWT validation and database lookup for the selected repository.
    pub fn allows(&self, owner: UserId, now: u64, action: Action) -> bool {
        if self.user == 0 || owner != self.user || self.revoked || self.expires <= now {
            return false;
        }
        match action {
            Action::Chat | Action::ManageCredentials => true,
            Action::RunIssue => matches!(self.role, Role::Maintainer | Role::Owner),
            Action::ApproveMerge => self.role == Role::Owner,
        }
    }
}
