import { ref, computed } from 'vue'
import { defineStore } from 'pinia'
import type { MatchResult, Invoice, PaymentRecord, InvoiceCategory, ItineraryPaymentPair, Trip, UnassignedReason, UnassignedReasonCode } from '../types'
import { invoke } from '@tauri-apps/api/core'

export const useMatchStore = defineStore('match', () => {
  const matches = ref<MatchResult[]>([])
  const unmatchedInvoices = ref<Invoice[]>([])
  const unmatchedPayments = ref<PaymentRecord[]>([])
  const loading = ref(false)
  const reimbursementHtml = ref<string | null>(null)

  // 报销表单信息：放在 store 中跨视图持久化，避免切换导出页时组件重挂载导致城市/日期被清空

  // 后端 segment_trips 返回的趟分组（snake_case）
  interface TripGroupDto {
    id: string
    destination: string
    travel_start: string
    travel_end: string
    ticket_ids: string[]
    invoice_ids: string[]
  }

  const trips = ref<Trip[]>([])
  // 用户已在匹配页确认「带着未处理项也要导出」，导出页据此不再重复弹同一个提示（读一次即清）
  const exportGapsAcknowledged = ref(false)
  // 匹配结果已变、趟次需重算。分趟是导出页的独立步骤，不在匹配时自动跑，
  // 所以这里作废旧趟次并置脏，由导出页进入时重算（见 needsSegmentation/resegment）。
  const tripsDirty = ref(false)
  // 待调整 = 已匹配但未归入任何趟（由 matches − trips 派生）。
  // 保证任何已匹配发票要么在趟内、要么出现在待调整区：手动补匹配、分趟未重算等状态漂移都会落到这里。
  const unassigned = computed<MatchResult[]>(() => {
    const inTrip = new Set<string>()
    for (const trip of trips.value) {
      for (const m of trip.matches) inTrip.add(m.invoice_id)
    }
    return matches.value.filter(m => !inTrip.has(m.invoice_id))
  })
  // 未归趟原因：分趟时由后端给出；此后手动移出/补匹配的场景由本 store 补写。
  // unassigned 是派生列表，原因必须能覆盖派生列表里的每一项，所以同样以 id 索引存储。
  const unassignedReasons = ref<Record<string, UnassignedReason>>({})
  const segmentOrigin = ref('')

  function reasonFor(invoiceId: string): UnassignedReason | undefined {
    return unassignedReasons.value[invoiceId]
  }

  /// 匹配结果已变但还没分趟。导出页进入时据此触发一次分趟，
  /// 避免"手动匹配后停在未分趟状态"这种半成品。
  function needsSegmentation(): boolean {
    return tripsDirty.value && matches.value.length > 0
  }

  function setReason(invoiceId: string, code: UnassignedReasonCode, detail: string) {
    unassignedReasons.value = { ...unassignedReasons.value, [invoiceId]: { invoice_id: invoiceId, code, detail } }
  }

  function isTicket(inv: Invoice) {
    return inv.category === 'Train' || inv.category === 'Flight'
  }

  /// 匹配结果变化后作废旧趟次：留在内存里会展示过期的分组与人工调整，
  /// 导出页据此重算。清空而非标记，是为了让"未归趟"不会因为陈旧趟次而算错。
  function invalidateTrips() {
    trips.value = []
    unassignedReasons.value = {}
    tripsDirty.value = true
  }

  async function resegment(matchResults: MatchResult[], origin: string) {
    // 先同步到 store 状态：unassigned 由 matches − trips 派生，必须与分趟用同一份已匹配列表
    matches.value = [...matchResults]
    const result = await invoke<{ trips: TripGroupDto[]; unassigned_ids: string[]; unassigned_reasons?: UnassignedReason[] }>('segment_trips', {
      matchResults,
      origin: origin || null,
    })
    trips.value = result.trips.map(t => ({
      id: t.id,
      destination: t.destination,
      travelStart: t.travel_start,
      travelEnd: t.travel_end,
      hotelLevel: '其他人员',
      ticketIds: t.ticket_ids,
      matches: t.invoice_ids
        .map(id => matches.value.find(m => m.invoice_id === id))
        .filter((m): m is MatchResult => !!m),
    }))
    // 原因以本次分趟结果为准：手动补写的理由属于旧的分趟快照，重分后必须丢弃，
    // 否则已归趟的发票仍带着过时理由。unassigned_reasons 缺字段时（旧后端）留空。
    unassignedReasons.value = {}
    for (const r of result.unassigned_reasons || []) {
      unassignedReasons.value[r.invoice_id] = r
    }
    // 兜底：无任何票据时全部作为单趟展示（保持原有单张导出可用）
    if (trips.value.length === 0 && !matches.value.some(m => isTicket(m.invoice))) {
      trips.value = [{
        id: 'trip-1',
        destination: '',
        travelStart: '',
        travelEnd: '',
        hotelLevel: '其他人员',
        ticketIds: [],
        matches: [...matches.value],
      }]
    }
    tripsDirty.value = false
  }

  function moveToTrip(invoiceId: string, targetTripId: string | null) {
    let match: MatchResult | undefined
    let fromTrip: Trip | undefined
    for (const trip of trips.value) {
      const idx = trip.matches.findIndex(m => m.invoice_id === invoiceId)
      if (idx >= 0) {
        match = trip.matches.splice(idx, 1)[0]
        fromTrip = trip
        if (isTicket(match.invoice)) {
          trip.ticketIds = trip.ticketIds.filter(id => id !== invoiceId)
        }
        break
      }
    }
    // 待调整中的发票不在任何趟里，直接从已匹配列表取（覆盖手动补匹配等未重算分趟的发票）
    if (!match) {
      match = matches.value.find(m => m.invoice_id === invoiceId)
    }
    if (!match) return
    // 目标为 null = 移出趟，留在待调整（派生列表自动包含）。补写原因，避免该行无理由
    if (targetTripId === null) {
      if (fromTrip) {
        const where = fromTrip.destination || '未设置目的地'
        setReason(invoiceId, 'MovedOut', `已手动从「${where}」这趟移出`)
      }
      return
    }
    const target = trips.value.find(t => t.id === targetTripId)
    if (target) {
      target.matches.push(match)
      if (isTicket(match.invoice) && !target.ticketIds.includes(invoiceId)) {
        target.ticketIds.push(invoiceId)
      }
      // 已归趟，清掉旧原因
      const { [invoiceId]: _dropped, ...rest } = unassignedReasons.value
      unassignedReasons.value = rest
    }
  }

  function createTripFromTicket(match: MatchResult) {
    // 已在某趟中的票据不重复归入；不在任何趟（含手动补匹配）的票据可直接建趟
    if (trips.value.some(t => t.matches.some(m => m.invoice_id === match.invoice_id))) return
    trips.value.push({
      id: `trip-${Date.now()}`,
      destination: match.invoice.arrival_city || '',
      travelStart: match.invoice.travel_date || '',
      travelEnd: match.invoice.travel_date || '',
      hotelLevel: '其他人员',
      ticketIds: [match.invoice_id],
      matches: [match],
    })
    const { [match.invoice_id]: _dropped, ...rest } = unassignedReasons.value
    unassignedReasons.value = rest
  }

  async function autoMatch(invoices: Invoice[], payments: PaymentRecord[], tolerance = 1.0) {
    loading.value = true
    try {
      const result = await invoke<{ matched: MatchResult[]; unmatched_invoices: Invoice[]; unmatched_payments: PaymentRecord[] }>(
        'auto_match', { invoices, payments, tolerance }
      )
      matches.value = result.matched
      unmatchedInvoices.value = result.unmatched_invoices
      unmatchedPayments.value = result.unmatched_payments
      // 匹配只负责发票↔支付，不碰分趟：分趟是导出页的独立步骤（见 resegment）。
      // 匹配结果一变，已算出的趟次与人工调整就都过期了，这里直接作废，等导出页重算。
      invalidateTrips()
    } catch (e) {
      // 后端反序列化/匹配失败时显式抛出，避免被静默吞掉（表现为"点击无反应"）
      console.error('自动匹配失败:', e)
      throw e
    } finally {
      loading.value = false
    }
  }

  function unmatchInvoice(invoiceId: string) {
    const match = matches.value.find(m => m.invoice_id === invoiceId)
    if (match) {
      matches.value = matches.value.filter(m => m.invoice_id !== invoiceId)
      unmatchedPayments.value = [...unmatchedPayments.value, ...match.payments]
      unmatchedInvoices.value = [...unmatchedInvoices.value, match.invoice]
    }
    // 同步清理趟内残留：未匹配的发票不应继续留在趟中（否则趟内展示与导出仍会带上）
    for (const trip of trips.value) {
      const idx = trip.matches.findIndex(m => m.invoice_id === invoiceId)
      if (idx >= 0) {
        trip.matches.splice(idx, 1)
        trip.ticketIds = trip.ticketIds.filter(id => id !== invoiceId)
      }
    }
  }

  /// 从匹配页删除一张发票：发票本身从两个列表中消失，但**它占用的支付要还回未匹配列表**
  /// （支付记录是账单里的事实，删发票不该连带删掉钱）。
  /// 与 unmatchInvoice 的区别：那张是把发票退回到"未匹配"等用户重配，这张是彻底删掉。
  /// @param keepTrips 待调整区的发票本就不属于任何一趟，删掉它不改变任何一趟的分组，
  ///   此时只清掉它的未归趟原因，保留用户已归趟/已移出的结果（导出页删除走这条）；
  ///   匹配页删除可能命中趟内发票，匹配结果变了就得让趟次整体作废重算。
  function deleteInvoice(invoiceId: string, keepTrips = false) {
    const match = matches.value.find(m => m.invoice_id === invoiceId)
    if (match) {
      matches.value = matches.value.filter(m => m.invoice_id !== invoiceId)
      unmatchedPayments.value = [...unmatchedPayments.value, ...match.payments]
    }
    unmatchedInvoices.value = unmatchedInvoices.value.filter(i => i.id !== invoiceId)
    // 同步清理趟内残留：发票已不存在，不应继续留在趟中（否则趟内展示与导出仍会带上）
    for (const trip of trips.value) {
      const idx = trip.matches.findIndex(m => m.invoice_id === invoiceId)
      if (idx >= 0) {
        trip.matches.splice(idx, 1)
        trip.ticketIds = trip.ticketIds.filter(id => id !== invoiceId)
      }
    }
    if (keepTrips) {
      // 该发票不在任何一趟里，趟次无需重算；只丢掉它自己的未归趟原因，
      // 留着会让"待调整"里出现一条指向已删发票的理由。
      const { [invoiceId]: _dropped, ...rest } = unassignedReasons.value
      unassignedReasons.value = rest
      return
    }
    invalidateTrips()
  }

  /// 把匹配数据从一张发票挪到另一张 —— 专用于「行程单占位发票」被合并进真实发票。
  ///
  /// 占位发票金额与真实发票相同，用户可能已经把它自动匹配到滴滴付款、甚至分进了某一趟；
  /// 合并后占位发票要被删掉，匹配关系必须跟着搬到真实发票上，否则那笔付款会退回未匹配、
  /// 趟里留下指向已删发票的悬空引用。
  ///
  /// 不调用 invalidateTrips：发票金额与类别都没变（合并只是把行程明细挂上去），
  /// 用户已确认的分趟结果仍然有效。
  function remapInvoiceId(fromId: string, toId: string, invoice: Invoice) {
    if (fromId === toId) return

    const from = matches.value.find(m => m.invoice_id === fromId)
    const to = matches.value.find(m => m.invoice_id === toId)

    if (from && to) {
      // 两张都匹配过：付款并到真实发票，去重后丢掉占位那条
      for (const pid of from.payment_ids) {
        if (to.payment_ids.includes(pid)) continue
        to.payment_ids.push(pid)
        const pay = from.payments.find(p => p.id === pid)
        if (pay) to.payments.push(pay)
      }
      to.amount_diff = Math.abs(to.invoice.amount - to.payments.reduce((s, p) => s + p.amount, 0))
      matches.value = matches.value.filter(m => m !== from)
    } else if (from) {
      from.invoice_id = toId
      from.invoice = invoice
    }

    // 趟内引用跟着换；同一趟里若已有真实发票，就不要放两份
    for (const trip of trips.value) {
      const idx = trip.matches.findIndex(m => m.invoice_id === fromId)
      if (idx < 0) continue
      trip.ticketIds = trip.ticketIds.map(id => (id === fromId ? toId : id))
      const dup = trip.matches.some(m => m.invoice_id === toId)
      const moved = dup ? undefined : matches.value.find(m => m.invoice_id === toId)
      trip.matches.splice(idx, 1)
      if (moved) trip.matches.splice(idx, 0, moved)
    }

    // 未匹配列表 / 未归趟原因
    unmatchedInvoices.value = unmatchedInvoices.value.filter(i => i.id !== fromId)
    const reason = unassignedReasons.value[fromId]
    if (reason) {
      const { [fromId]: _dropped, ...rest } = unassignedReasons.value
      unassignedReasons.value = rest[toId] ? rest : { ...rest, [toId]: { ...reason, invoice_id: toId } }
    }
  }

  /// 从匹配结果中摘除一笔支付：同步 payments/payment_ids/行程配对与金额差。
  /// 调用方负责处理摘除后 payments 为空的情况（整张取消匹配）。
  function detachPaymentFromMatch(match: MatchResult, paymentId: string) {
    match.payments = match.payments.filter(p => p.id !== paymentId)
    match.payment_ids = match.payment_ids.filter(id => id !== paymentId)
    if (match.itinerary_payment_pairs?.length) {
      match.itinerary_payment_pairs = match.itinerary_payment_pairs.filter(pair => pair.payment_id !== paymentId)
    }
    match.amount_diff = Math.abs(match.invoice.amount - match.payments.reduce((s, p) => s + p.amount, 0))
  }

  /// 手动匹配抢占：选中已被其他发票使用的支付时，先从原发票匹配中移除；
  /// 原发票因此没有任何支付时整张回到未匹配列表（含趟内残留清理）。
  function takeOverUsedPayments(invoiceId: string, payments: PaymentRecord[]) {
    const selectedIds = new Set(payments.map(p => p.id))
    if (selectedIds.size === 0) return
    const affected = matches.value.filter(
      m => m.invoice_id !== invoiceId && m.payments.some(p => selectedIds.has(p.id)),
    )
    for (const m of affected) {
      const takenIds = m.payments.filter(p => selectedIds.has(p.id)).map(p => p.id)
      for (const id of takenIds) detachPaymentFromMatch(m, id)
      if (m.payments.length === 0) {
        unmatchInvoice(m.invoice_id)
      } else if (m.payments.length === 1) {
        m.match_type = 'OneToOne'
      }
    }
  }

  async function manualMatch(
    invoice: Invoice,
    payments: PaymentRecord[],
    itineraryPaymentPairs: ItineraryPaymentPair[] = [],
  ) {
    // 先抢占选中的已用支付（从原发票匹配移除），再走正常手动匹配流程
    takeOverUsedPayments(invoice.id, payments)
    unmatchInvoice(invoice.id)
    const matchResult: MatchResult = await invoke('manual_match', {
      invoice,
      payments,
      itineraryPaymentPairs,
    })
    matches.value.push(matchResult)
    unmatchedInvoices.value = unmatchedInvoices.value.filter(i => i.id !== invoice.id)
    const usedIds = new Set(payments.map(p => p.id))
    unmatchedPayments.value = unmatchedPayments.value.filter(p => !usedIds.has(p.id))
    // 手动匹配只改发票↔支付关系，趟次留给导出页重算（与 autoMatch 同一约定）
    invalidateTrips()
  }

  /// 手动补录的支付记录：直接进未匹配支付列表，与自动匹配产出的候选同一入口，
  /// 之后确认匹配 / 重新自动匹配都能正常处理它
  function registerManualPayment(payment: PaymentRecord) {
    if (unmatchedPayments.value.some(p => p.id === payment.id)) return
    unmatchedPayments.value = [...unmatchedPayments.value, payment]
  }

  function removePayment(invoiceId: string, paymentId: string) {
    const match = matches.value.find(m => m.invoice_id === invoiceId)
    if (!match) return
    const removed = match.payments.find(p => p.id === paymentId)
    if (!removed) return
    detachPaymentFromMatch(match, paymentId)
    if (match.payments.length === 0) {
      unmatchInvoice(invoiceId)
    } else {
      unmatchedPayments.value = [...unmatchedPayments.value, removed]
      if (match.payments.length === 1) {
        match.match_type = 'OneToOne'
      }
    }
    invalidateTrips()
  }

  function updateInvoiceCategory(invoiceId: string, category: InvoiceCategory) {
    const match = matches.value.find(m => m.invoice_id === invoiceId)
    if (match) {
      match.invoice = { ...match.invoice, category }
      // 类别决定归趟口径（市内交通查城市、酒店查入住日），改了就得重算
      invalidateTrips()
    }
    const inv = unmatchedInvoices.value.find(i => i.id === invoiceId)
    if (inv) {
      inv.category = category
    }
  }

  async function renderReimbursementHtml(
    formInfo: {
      name: string
      department: string
      destination: string
      travelStart: string
      travelEnd: string
      companions: number
      hotelLevel: string
    },
    matchesOverride?: MatchResult[],
  ): Promise<string> {
    const results = matchesOverride ?? matches.value
    if (results.length === 0) {
      reimbursementHtml.value = null
      return ''
    }
    const html = await invoke<string>('render_reimbursement_html', {
      matchResults: results,
      name: formInfo.name,
      department: formInfo.department,
      destination: formInfo.destination,
      travelStart: formInfo.travelStart,
      travelEnd: formInfo.travelEnd,
      companions: formInfo.companions,
      hotelLevel: formInfo.hotelLevel,
    })
    reimbursementHtml.value = html
    return html
  }

  async function saveReimbursementHtml(formInfo: {
    name: string
    department: string
    destination: string
    travelStart: string
    travelEnd: string
    companions: number
    hotelLevel: string
  }): Promise<string> {
    const outputPath = await invoke<string>('generate_reimbursement_html', {
      matchResults: matches.value,
      name: formInfo.name,
      department: formInfo.department,
      destination: formInfo.destination,
      travelStart: formInfo.travelStart,
      travelEnd: formInfo.travelEnd,
      companions: formInfo.companions,
      hotelLevel: formInfo.hotelLevel,
      outputPath: `报销单_${new Date().toISOString().slice(0, 10)}.html`,
    })
    return outputPath
  }

  function clearMatches() {
    matches.value = []
    unmatchedInvoices.value = []
    unmatchedPayments.value = []
    reimbursementHtml.value = null
    trips.value = []
    segmentOrigin.value = ''
    unassignedReasons.value = {}
    tripsDirty.value = false
  }

  // 就地更新 match 中的发票（趟内/待调整引用同一 MatchResult 对象，自动同步）
  // 未匹配发票不在 matches 里，单独同步它的副本，否则改了水单/类别后仍是旧对象
  function updateMatchInvoice(updated: Invoice) {
    for (const m of matches.value) {
      if (m.invoice_id === updated.id) m.invoice = updated
    }
    if (unmatchedInvoices.value.some(i => i.id === updated.id)) {
      unmatchedInvoices.value = unmatchedInvoices.value.map(i =>
        i.id === updated.id ? updated : i,
      )
    }
  }

  function acknowledgeExportGaps() {
    exportGapsAcknowledged.value = true
  }
  // 取出并复位确认标记：导出页只在这一次进入时免提示
  function consumeExportAcknowledge(): boolean {
    const acknowledged = exportGapsAcknowledged.value
    exportGapsAcknowledged.value = false
    return acknowledged
  }

  return {
    matches, unmatchedInvoices, unmatchedPayments, loading, reimbursementHtml,
    trips, unassigned, unassignedReasons, segmentOrigin, reasonFor,
    needsSegmentation,
    autoMatch, unmatchInvoice, deleteInvoice, manualMatch, removePayment, updateInvoiceCategory,
    registerManualPayment, remapInvoiceId,
    renderReimbursementHtml, saveReimbursementHtml, clearMatches,
    resegment, moveToTrip, createTripFromTicket, updateMatchInvoice,
    acknowledgeExportGaps, consumeExportAcknowledge,
  }
})
