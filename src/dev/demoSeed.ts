/**
 * dev 专用演示数据：仅在 `vite dev` 且 URL 带 `?demo` 时注入。
 * 用途：界面设计走查 / 截图验收，无需真实 OCR 与账单文件即可看到完整数据态。
 * 生产构建不包含任何效果（import.meta.env.DEV 为 false 时 main.ts 不会动态引入本模块）。
 */
import { useInvoiceStore } from '../stores/invoice'
import { usePaymentStore } from '../stores/payment'
import { useMatchStore } from '../stores/match'
import type { Invoice, PaymentRecord, MatchResult, Trip } from '../types'

export function shouldSeedDemo(): boolean {
  return new URLSearchParams(window.location.search).has('demo')
}

function inv(id: string, over: Partial<Invoice>): Invoice {
  return {
    id,
    invoice_number: '',
    amount: 0,
    seller_name: '',
    item_name: '',
    date: '2026-09-28',
    category: 'Other',
    source: { type: 'Pdf', path: `C:/demo/${id}.pdf` },
    itineraries: [],
    hotel_detail: null,
    ...over,
  }
}

function pay(id: string, over: Partial<PaymentRecord>): PaymentRecord {
  return {
    id,
    transaction_id: `420000${id}`,
    transaction_time: '2026-09-28 10:00:00',
    amount: 0,
    original_amount: 0,
    refund_amount: 0,
    discount: 0,
    merchant_name: '',
    source: 'Wechat',
    category: '交通出行',
    payment_method: '零钱',
    ...over,
  }
}

function matched(invoice: Invoice, payments: PaymentRecord[], over: Partial<MatchResult> = {}): MatchResult {
  return {
    invoice_id: invoice.id,
    invoice,
    payment_ids: payments.map(p => p.id),
    payments,
    match_type: payments.length > 1 ? 'OneToMany' : 'OneToOne',
    confidence: 0.96,
    amount_diff: Math.abs(invoice.amount - payments.reduce((s, p) => s + p.amount, 0)),
    ...over,
  }
}

export function seedDemoData() {
  const invoiceStore = useInvoiceStore()
  const paymentStore = usePaymentStore()
  const matchStore = useMatchStore()

  // ── 行程一：长沙出差（完整一趟：往返高铁 + 住宿 4 晚 + 市内交通一对多 + 餐饮） ──
  const trainOut = inv('cs-train-out', {
    invoice_number: 'E029771835', amount: 314.5, seller_name: '中国铁路网络有限公司',
    item_name: '高铁票', category: 'Train', date: '2026-09-20', travel_date: '2026-09-28', travel_time: '08:12',
    departure_city: '北京', arrival_city: '长沙',
  })
  const trainBack = inv('cs-train-back', {
    invoice_number: 'E029882014', amount: 314.5, seller_name: '中国铁路网络有限公司',
    item_name: '高铁票', category: 'Train', date: '2026-09-21', travel_date: '2026-10-02', travel_time: '17:40',
    departure_city: '长沙', arrival_city: '北京',
  })
  const hotel = inv('cs-hotel', {
    invoice_number: '073188255011', amount: 1432, seller_name: '长沙君悦酒店',
    item_name: '住宿费', category: 'Hotel', date: '2026-10-02',
    hotel_detail: { check_in: '2026-09-28', check_out: '2026-10-02', nights: 4, nightly_rate: 358 },
  })
  const taxi = inv('cs-taxi', {
    invoice_number: '91430100MA4L', amount: 96.3, seller_name: '滴滴出行科技有限公司',
    item_name: '网约车服务费', category: 'CityTransport', date: '2026-10-02',
    itineraries: [
      { date_time: '09-28 12:30', provider: '滴滴快车', pickup: '长沙南站', dropoff: '君悦酒店', amount: 38.5, city: '长沙', incomplete_fields: [] },
      { date_time: '09-30 09:05', provider: '滴滴快车', pickup: '君悦酒店', dropoff: '岳麓山', amount: 22.8, city: '长沙', incomplete_fields: [] },
      { date_time: '10-02 15:20', provider: '滴滴快车', pickup: '君悦酒店', dropoff: '长沙南站', amount: 35.0, city: '长沙', incomplete_fields: [] },
    ],
  })
  const meal = inv('cs-meal', {
    invoice_number: '24430100NPCY', amount: 186, seller_name: '长沙文和友餐饮有限公司',
    item_name: '餐饮服务', category: 'Meal', date: '2026-09-29',
  })

  const pTrainOut = pay('p-cs-train-out', { amount: 314.5, original_amount: 314.5, merchant_name: '中国铁路12306', transaction_time: '2026-09-20 10:22:31', source: 'Alipay', payment_method: '余额宝' })
  const pTrainBack = pay('p-cs-train-back', { amount: 314.5, original_amount: 314.5, merchant_name: '中国铁路12306', transaction_time: '2026-09-21 08:41:02', source: 'Alipay', payment_method: '余额宝' })
  const pHotel = pay('p-cs-hotel', { amount: 1432, original_amount: 1432, merchant_name: '长沙君悦酒店', transaction_time: '2026-09-20 21:05:44', payment_method: '招商银行信用卡' })
  const pTaxi1 = pay('p-cs-taxi-1', { amount: 38.5, original_amount: 38.5, merchant_name: '滴滴出行', transaction_time: '2026-09-28 13:02:18' })
  const pTaxi2 = pay('p-cs-taxi-2', { amount: 22.8, original_amount: 22.8, merchant_name: '滴滴出行', transaction_time: '2026-09-30 09:31:52' })
  const pTaxi3 = pay('p-cs-taxi-3', { amount: 35.0, original_amount: 35.0, merchant_name: '滴滴出行', transaction_time: '2026-10-02 15:47:09' })
  const pMeal = pay('p-cs-meal', { amount: 186, original_amount: 186, merchant_name: '文和友老长沙龙虾馆', transaction_time: '2026-09-29 19:58:37' })

  const mTrainOut = matched(trainOut, [pTrainOut])
  const mTrainBack = matched(trainBack, [pTrainBack])
  const mHotel = matched(hotel, [pHotel])
  const mTaxi = matched(taxi, [pTaxi1, pTaxi2, pTaxi3], {
    itinerary_payment_pairs: [
      { itinerary_index: 0, payment_id: 'p-cs-taxi-1' },
      { itinerary_index: 1, payment_id: 'p-cs-taxi-2' },
      { itinerary_index: 2, payment_id: 'p-cs-taxi-3' },
    ],
  })
  const mMeal = matched(meal, [pMeal])

  const tripChangsha: Trip = {
    id: 'trip-changsha',
    destination: '长沙',
    travelStart: '2026-09-28',
    travelEnd: '2026-10-02',
    hotelLevel: '其他人员',
    ticketIds: ['cs-train-out', 'cs-train-back'],
    matches: [mTrainOut, mHotel, mTaxi, mMeal, mTrainBack],
  }

  // ── 行程二：上海出差（去程已定，返程票未开——住宿 1 晚，状态「待完善」） ──
  const flightOut = inv('sh-flight-out', {
    invoice_number: 'CA98765432101', amount: 1080, seller_name: '中国国际航空股份有限公司',
    item_name: '机票', category: 'Flight', date: '2026-10-08', travel_date: '2026-10-12', travel_time: '09:30',
    departure_city: '北京', arrival_city: '上海',
  })
  const shHotel = inv('sh-hotel', {
    invoice_number: '310105SH8821', amount: 620, seller_name: '上海静安昆仑大酒店',
    item_name: '住宿费', category: 'Hotel', date: '2026-10-13',
    hotel_detail: { check_in: '2026-10-12', check_out: '2026-10-13', nights: 1, nightly_rate: 620 },
  })
  const pFlight = pay('p-sh-flight', { amount: 1080, original_amount: 1080, merchant_name: '中国国航', transaction_time: '2026-10-08 14:12:08', source: 'Alipay', payment_method: '花呗' })
  const pShHotel = pay('p-sh-hotel', { amount: 620, original_amount: 620, merchant_name: '静安昆仑大酒店', transaction_time: '2026-10-08 14:15:33', payment_method: '零钱' })

  const tripShanghai: Trip = {
    id: 'trip-shanghai',
    destination: '上海',
    travelStart: '2026-10-12',
    travelEnd: '2026-10-13',
    hotelLevel: '其他人员',
    ticketIds: ['sh-flight-out'],
    matches: [matched(flightOut, [pFlight]), matched(shHotel, [pShHotel])],
  }

  // ── 未归档：日期对不上任何一趟的餐饮票 ──
  const strayMeal = inv('stray-meal', {
    invoice_number: '11024415BJCY', amount: 68, seller_name: '北京肯德基有限公司',
    item_name: '餐饮服务', category: 'Meal', date: '2026-08-15',
  })
  const pStray = pay('p-stray', { amount: 68, original_amount: 68, merchant_name: '肯德基', transaction_time: '2026-08-15 12:20:41' })
  const mStray = matched(strayMeal, [pStray])

  // ── 待处理：两张未匹配发票 + 若干未匹配支付 + 一条解析失败 ──
  const unmatched1 = inv('um-invoice-1', {
    invoice_number: '04403190SZTX', amount: 45.2, seller_name: '深圳地铁集团',
    item_name: '市内交通费', category: 'CityTransport', date: '2026-10-05',
  })
  const unmatched2 = inv('um-invoice-2', {
    invoice_number: 'BJYD20261008', amount: 260, seller_name: '北京友道图书有限公司',
    item_name: '图书', category: 'Other', date: '2026-10-08',
  })
  const loosePayments = [
    pay('p-loose-1', { amount: 12, original_amount: 12, merchant_name: '便利蜂', transaction_time: '2026-09-28 08:51:12', category: '餐饮食品' }),
    pay('p-loose-2', { amount: 58, original_amount: 68, discount: 10, merchant_name: '瑞幸咖啡', transaction_time: '2026-09-29 14:33:27', category: '餐饮食品' }),
    pay('p-loose-3', { amount: 150, original_amount: 150, refund_amount: 150, merchant_name: '京东商城', transaction_time: '2026-10-01 20:15:03', category: '网络购物', source: 'Alipay' }),
  ]

  invoiceStore.invoices = [
    trainOut, hotel, taxi, meal, trainBack,
    flightOut, shHotel,
    strayMeal, unmatched1, unmatched2,
  ]
  invoiceStore.parseErrors = [{
    id: 'demo-err-1',
    filePath: 'C:/demo/发票_损坏文件.pdf',
    fileName: '发票_损坏文件.pdf',
    message: 'PDF 解析失败：文件可能已损坏或加密（演示数据）',
  }]

  paymentStore.payments = [
    pTrainOut, pTrainBack, pHotel, pTaxi1, pTaxi2, pTaxi3, pMeal,
    pFlight, pShHotel, pStray, ...loosePayments,
  ]

  matchStore.matches = [mTrainOut, mHotel, mTaxi, mMeal, mTrainBack, matched(flightOut, [pFlight]), matched(shHotel, [pShHotel]), mStray]
  matchStore.trips = [tripChangsha, tripShanghai]
  matchStore.unmatchedInvoices = [unmatched1, unmatched2]
  matchStore.unmatchedPayments = loosePayments
  matchStore.unassignedReasons = {
    'stray-meal': { invoice_id: 'stray-meal', code: 'DateOutOfRange', detail: '开票日期 2026-08-15，不在任何一趟出差区间内' },
  }
  // 演示数据直接进入数据态：跳过档案架的完整性提示弹窗
  matchStore.acknowledgeExportGaps()
}
