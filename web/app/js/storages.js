// Plain functions about storages, no page.

/** Whether a change of a storage can delete recordings: fewer days, a smaller limit or more space left free. */
export function keepsLess({ keep, reserve_gb: reserve }, { days = keep.days, limit_gb: limit = keep.limit_gb ?? 0, reserve_gb: wanted = reserve }) {
  const most = (limitGb) => limitGb || Infinity;
  return days < keep.days || most(limit) < most(keep.limit_gb) || wanted > reserve;
}
