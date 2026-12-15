---
title: Electricity prices and cost
sidebar_position: 11.2
description: Enter your electricity prices over time and a currency, see what each day costs on the Energy page, and read the yearly cost report, which you can print to PDF.
---

Nidoo can show what your electricity costs. You enter your prices, and the hub multiplies them by the energy your meter records. You see the cost of a day on the Energy page, and a full year on the report page.

Nidoo keeps no price until you enter one. Until then, no cost is shown anywhere.

## Prices change over time

Your supplier or your rates change from time to time. For that reason, prices are kept as **periods**. A period starts on a date and stays in force until the next period starts. Each time your contract changes, add a new period with the date of the change. Past periods stay in place, so an old day is priced with the rates that applied to it.

## Enter your prices

Open **Settings → Home** and find the **Electricity prices** block, under the off-peak hours.

1. Pick the **currency**. EUR, USD, GBP and CHF are in the list. For any other currency, choose **Other (3-letter code)** and type its code, such as `SEK`.
2. Press **Add a price period** and fill in:
   - **From**: the first day this price applies.
   - **Supplier** (optional): a name for your own reference, such as the company's name.
   - **Price per kWh**: what you pay for a kWh bought at peak, or for every kWh when you have a single price.
   - **Off-peak price per kWh**: what you pay for a kWh bought off-peak. Leave it empty if you have one price for all hours. This field appears when you have off-peak hours set.
   - **Subscription per month**: the fixed monthly fee.
   - **Export paid per kWh**: what you are paid for each kWh you send back to the grid. Enter 0 when exported power is not paid.
3. Save.

Enter the prices **as your bill shows them, including tax**. Nidoo uses them as they are.

To correct a period, edit it. To remove one, delete it. You can add periods for past dates to see what earlier years cost, as long as your meter kept its history (see [History](history.md)).

:::note
Once a currency is set, you can change it but you cannot remove it. Nidoo then keeps showing costs in that currency.
:::

## The cost of a day on the Energy page

Under the grid day chart on the [Energy page](web-ui.md#energy), one line shows the cost of that day. For example:

- French: `3,42 € · HC 1,10 · HP 1,80 · abo 0,52`
- English: `€3.42 · off-peak 1.10 · peak 1.80 · subscription 0.52`

The first figure is the total. The other figures are the off-peak energy cost, the peak energy cost and the subscription share for the day. A subscription is spread over the days of the month, so a full month adds up to the monthly fee on your bill. If you sold energy, the line adds the export income, such as `· revente 0,20` in French or `· export 0.20` in English. It appears only when it is not zero.

Today's figure covers the day so far, plus the full day's subscription. The line also uses the current hour, which the report does not: the report counts complete hours only, so the current hour shows on the Energy page before it shows in the report.

If you have not entered prices, or no period covers the day, the line says **Add your prices** and links to the settings. Click **Report →** at the end of the line to open the report.

## The report

Open the report from **Report →** on the Energy page, or at `/energy/report`.

- **Year**: pick the year with the previous and next arrows. It opens on the current year.
- **Tiles** at the top: the cost (so far, for the current year), the kWh you bought, the average price per kWh, the solar savings, and the change against the same dates last year.
- **Monthly bars**: the cost of each month, split into off-peak, peak and subscription. Hover a bar to see the figures. A month with no price shows its kWh only, with a "no price" mark.
- **Monthly table**: the kWh bought off-peak and at peak, the kWh exported, each cost part (with an export income column when you are paid for exports), the total and the supplier. Last year's kWh for each month appears too.

Months with incomplete data are marked **incomplete data**. This happens when less than 95 % of the hours of that month were recorded, for example when the hub was off. The change against last year shows "—" when the totals of either year are incomplete, because the comparison would not be fair.

When some days of the year have no price, the average price shows "—" and a note says how many days have none, because the average would be wrong.

### Print or save as PDF

Press **Ctrl+P** (Windows and Linux) or **Cmd+P** (Mac) on the report page. In the print window, choose **Save as PDF**. The page is laid out for A4 paper, with the tables expanded and the buttons hidden.

## How the figures are worked out

The report uses the hourly records of your meters. Each hour is split between off-peak and peak using the off-peak hours that were in force on that day.

If an **off-peak device** drives your tariff (see [Energy](web-ui.md#energy) in the web UI guide), the Energy page follows the device's own readings for each moment. The report uses the hours and the off-peak windows. So a day's cost can differ slightly between the Energy page and the report. The difference is usually small.

## For assistants and scripts

Costs are also available to the [HTTP API](../reference/http-api.md) and to [MCP](../reference/mcp-tools.md):

- `GET /api/v1/energy/cost?from=YYYY-MM-DD&to=YYYY-MM-DD&per=day|month` returns one row per day or per month, and the totals. `to` is capped at today, and a range can cover at most 400 days.
- The MCP tool `get_energy_cost` takes the same `from`, `to` and `per` arguments.

Prices come from the same settings as above, so `get_home_settings` shows them. A row without a price shows `null` for its cost instead of zero.
