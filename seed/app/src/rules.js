// 経費申請の運用ルール。判定はすべてここに集める。

// 上長の承認が要る金額 (この額以上)
export const MANAGER_APPROVAL_THRESHOLD = 50000;

// 申請に必要な承認者の役職を返す
export function requiredApprovals(amount) {
  const approvals = [];
  if (amount >= MANAGER_APPROVAL_THRESHOLD) approvals.push('上長');
  return approvals;
}

// 新しい申請を受け付けてよいか。だめなら理由を返す
export function checkNewExpense({ applicant, title, amount, hasReceipt }) {
  if (!applicant || !title) return '申請者と件名を入力してください';
  if (!Number.isInteger(amount) || amount <= 0) return '金額は 1 円以上の整数で入力してください';
  if (hasReceipt !== true) return '領収書の添付がない経費は申請できません';
  return null;
}

// 編集してよいか。だめなら理由を返す
export function checkEdit(expense) {
  if (expense.status === '承認済み') return '承認済みの経費は編集できません';
  return null;
}

// 承認してよいか。だめなら理由を返す
export function checkApprove(expense, approver) {
  if (!approver) return '承認者を入力してください';
  if (approver === expense.applicant) return '申請者本人は自分の経費を承認できません';
  return null;
}

// 却下してよいか。だめなら理由を返す
export function checkReject(expense, approver, reason) {
  if (!approver) return '承認者を入力してください';
  if (!reason || !String(reason).trim()) return '却下には理由の入力が必要です';
  return null;
}

// 画面に出す今のルールの説明
export function describeRules() {
  return [
    `${MANAGER_APPROVAL_THRESHOLD.toLocaleString('ja-JP')}円以上の経費は上長の承認が必要`,
    '領収書の添付がない経費は申請できない',
    '承認済みの経費は編集できない',
    '却下には理由が必要',
    '申請者本人は自分の経費を承認できない',
  ];
}
